{
  pkgs,
  lib,
  config,
  ...
}: let
  cfg = config.services.awww;

  wallpapersPkg =
    pkgs.runCommand "hypr-wallpapers" {
      preferLocalBuild = true;
    } ''
      mkdir -p $out
      cp -r ${./wallpapers}/. $out/
      cp ${./background.gif} $out/
    '';

  wallpaperNames = lib.naturalSort (
    lib.attrNames (lib.filterAttrs (_: t: t == "regular") (builtins.readDir ./wallpapers))
  );

  wallpaperFiles = map (name: "${wallpapersPkg}/${name}") wallpaperNames;
  defaultWallpaper = lib.head wallpaperFiles;

  switchWallpaper = pkgs.writers.writePython3Bin "awww-switch-wallpaper" {} ''
    from pathlib import Path
    import subprocess
    import sys


    AWWW = "${lib.getExe' cfg.package "awww"}"


    def current_wallpaper_name() -> str:
        output = subprocess.check_output([AWWW, "query"], text=True)
        lines = [line for line in output.splitlines() if line]

        if not lines:
            return ""

        current_path = lines[-1].split()[-1]
        return Path(current_path).name


    def next_wallpaper(wallpapers: list[str]) -> str:
        current_name = current_wallpaper_name()

        for index, wallpaper in enumerate(wallpapers):
            if Path(wallpaper).name == current_name:
                return wallpapers[(index + 1) % len(wallpapers)]

        return wallpapers[0]


    def main() -> int:
        wallpapers = sys.argv[1:]

        if not wallpapers:
            print("no wallpapers have been specified", file=sys.stderr)
            return 1

        subprocess.run([AWWW, "img", next_wallpaper(wallpapers)], check=True)
        return 0


    if __name__ == "__main__":
        raise SystemExit(main())
  '';

  wallpaperArgs = lib.concatStringsSep " " (map lib.escapeShellArg wallpaperFiles);

  confirmSwitch = pkgs.writeShellApplication {
    name = "awww-confirm-switch";
    runtimeInputs = [pkgs.coreutils pkgs.libnotify pkgs.glib];
    text = ''
      state="$XDG_RUNTIME_DIR/awww-switch-armed"
      now=$(date +%s%N)
      id="" since=0
      read -r id since 2>/dev/null <"$state" || true
      age=$((now - since))

      if [[ $id == unlocked ]] && ((age < 10000000000)); then
        echo "unlocked $now" >"$state"
        exec ${lib.getExe switchWallpaper} ${wallpaperArgs}
      fi

      if [[ -n $id && $id != unlocked ]] && ((age < 3000000000)); then
        gdbus call --session --dest org.freedesktop.Notifications \
          --object-path /org/freedesktop/Notifications \
          --method org.freedesktop.Notifications.CloseNotification "$id" >/dev/null || true
        echo "unlocked $now" >"$state"
        exec ${lib.getExe switchWallpaper} ${wallpaperArgs}
      fi

      id=$(notify-send -p -t 3000 -a awww "Switch wallpaper?" "Press SUPER+L again")
      echo "$id $now" >"$state"
    '';
  };

  awwwImg = "${lib.getExe' cfg.package "awww"} img ${lib.escapeShellArg defaultWallpaper}";

  awwwRestore = pkgs.writeShellScript "awww-restore" ''
    for _ in $(${pkgs.coreutils}/bin/seq 50); do
      ${lib.getExe' cfg.package "awww"} query >/dev/null 2>&1 && exec ${awwwImg}
      ${pkgs.coreutils}/bin/sleep 0.1
    done
    exit 1
  '';
in {
  services.awww.enable = true;

  systemd.user.services.awww.Service.ExecStartPost = "-${awwwRestore}";

  wayland.windowManager.hyprland.extraConfig = lib.mkIf config.wayland.windowManager.hyprland.enable ''
    hl.on("hyprland.start", function()
      hl.exec_cmd("${awwwImg}")
    end)

    hl.on("monitor.added", function(m)
      hl.exec_cmd("${awwwImg} -o " .. m.name)
    end)

    hl.bind("SUPER + L", hl.dsp.exec_cmd("${lib.getExe confirmSwitch}"))
  '';
}
