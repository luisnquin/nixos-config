# https://wiki.hypr.land/Configuring/Basics/Binds/
{
  config,
  pkgs,
  lib,
  ...
}: let
  inherit (lib.generators) mkLuaInline;

  mainMod = "SUPER";
  hyprctlCmd = lib.getExe' pkgs.hyprland "hyprctl";

  vicinaeCmd = lib.getExe' config.programs.vicinae.package "vicinae";

  # `deeplink` only opens; it never closes an already-open window like `toggle` does.
  vicinaeApps = pkgs.writeShellScript "vicinae-apps-toggle" ''
    if ${vicinaeCmd} state open; then
      exec ${vicinaeCmd} close
    fi
    exec ${vicinaeCmd} deeplink vicinae://launch/applications
  '';

  grimblastCmd = lib.getExe (pkgs.grimblast.overrideAttrs {
    prePatch = ''
      substituteInPlace ./grimblast --replace '-t 3000' '-t 3000 -i ${./crop.512.png}'
    '';
  });

  hyprPrintScreen = let
    inherit (lib) getExe;
    askTargetCmd = "${getExe pkgs.hyprshot} -m output -m \"$(${hyprctlCmd} -j monitors | ${getExe pkgs.jq} -r '.[] | select(.focused).name')\" --clipboard-only";
    allTargetsCmd = "${grimblastCmd} --notify copy screen";
    evalCmd = "${hyprctlCmd} monitors all -j | ${getExe pkgs.jq} \". | length\"";
  in
    pkgs.writeShellScript "hypr-print-screen" ''
      if [ "$(${evalCmd})" -eq 1 ]; then
        exec ${allTargetsCmd}
      else
        exec ${askTargetCmd}
      fi
    '';

  pctlCmd = lib.getExe pkgs.playerctl;
  pctlFallback = cmd: "bash -c 'if ${pctlCmd} --player=spotify status 2>/dev/null | grep -q Playing; then ${pctlCmd} ${cmd} --player=spotify; else ${pctlCmd} ${cmd}; fi'";

  withMesaEgl = cmd: "__EGL_VENDOR_LIBRARY_FILENAMES=/run/opengl-driver/share/glvnd/egl_vendor.d/50_mesa.json ${cmd}";

  sound = flags: dspExec "${lib.getExe pkgs.scripts.sys-sound} ${flags}";
  brightness = flags: dspExec "${lib.getExe pkgs.scripts.sys-brightness} ${flags}";
  hyprstfu = flags: dspExec "${lib.getExe pkgs.hyprstfu} ${flags}";

  toLua' = lib.generators.toLua {};

  dsp = expr: mkLuaInline "hl.dsp.${expr}";
  dspExec = cmd: dsp "exec_cmd(${toLua' cmd})";
  layoutMsg = msg: dsp "layout(${toLua' msg})";
  focusWs = ws: dsp "focus({ workspace = ${toLua' ws} })";
  moveWs = ws: dsp "window.move({ workspace = ${toLua' ws} })";
  resize = x: y: dsp "window.resize({ x = ${toString x}, y = ${toString y}, relative = true })";

  # send_shortcut can leave the synthetic key stuck; split it into down/up.
  sendOnce = modsExpr: key: ''
    hl.dispatch(hl.dsp.send_key_state({ mods = ${modsExpr}, key = ${toLua' key}, state = "down" }))
    hl.timer(function()
      hl.dispatch(hl.dsp.send_key_state({ mods = ${modsExpr}, key = ${toLua' key}, state = "up" }))
    end, { timeout = 50, type = "oneshot" })
  '';

  clip = key: terminalMods:
    mkLuaInline ''
      function()
        local w = hl.get_active_window()
        local mods = "CTRL"
        for _, tag in ipairs((w and w.tags) or {}) do
          if tag:gsub("%*$", "") == "terminal" then
            mods = ${toLua' terminalMods}
          end
        end
        for _, layer in ipairs(hl.get_layers({ namespace = "vicinae" })) do
          if layer.mapped then
            mods = "CTRL"
          end
        end
        ${sendOnce "mods" key}
      end
    '';

  b = keys: dsp: {
    _args = [keys dsp];
  };

  bm = keys: dsp: {
    _args = [keys dsp {mouse = true;}];
  };

  wsKeys = ["1" "2" "3" "4" "5" "6" "7" "8" "9" "0"];
in {
  wayland.windowManager.hyprland.settings.bind =
    map (dir: b "${mainMod} + ${dir}" (dsp "focus({ direction = ${toLua' dir} })")) ["left" "right" "up" "down"]
    ++ lib.imap1 (ws: key: b "${mainMod} + ${key}" (focusWs ws)) wsKeys
    ++ [
      (b "${mainMod} + apostrophe" (focusWs "name:~"))
    ]
    ++ lib.imap1 (ws: key: b "${mainMod} + SHIFT + ${key}" (moveWs ws)) wsKeys
    ++ [
      (b "${mainMod} + SHIFT + apostrophe" (moveWs "name:~"))

      (b "${mainMod} + SHIFT + h" (resize (-40) 0))
      (b "${mainMod} + SHIFT + l" (resize 40 0))
      (b "${mainMod} + SHIFT + k" (resize 0 (-40)))
      (b "${mainMod} + SHIFT + j" (resize 0 40))

      (b "${mainMod} + mouse_down" (focusWs "e+1"))
      (b "${mainMod} + mouse_up" (focusWs "e-1"))

      (b "${mainMod} + SPACE" (dsp ''window.float({ action = "toggle" })''))
      (b "${mainMod} + S" (layoutMsg "togglesplit"))

      # scrolling layout: https://wiki.hypr.land/Configuring/Layouts/Scrolling-Layout/
      (b "${mainMod} + comma" (layoutMsg "move -col"))
      (b "${mainMod} + period" (layoutMsg "move +col"))
      (b "${mainMod} + SHIFT + comma" (layoutMsg "swapcol l"))
      (b "${mainMod} + SHIFT + period" (layoutMsg "swapcol r"))
      (b "${mainMod} + CTRL + comma" (layoutMsg "colresize -conf"))
      (b "${mainMod} + CTRL + period" (layoutMsg "colresize +conf"))
      (b "${mainMod} + E" (layoutMsg "consume_or_expel next"))
      (b "${mainMod} + G" (layoutMsg "fit expand"))

      (b "${mainMod} + SHIFT + W" (dsp "window.close()"))
      (b "${mainMod} + SHIFT + MINUS" (dsp ''window.pseudo({ action = "toggle" })''))
      (b "${mainMod} + F" (dsp ''window.fullscreen({ action = "toggle" })''))

      (b "${mainMod} + RETURN" (dspExec (lib.getExe config.programs.ghostty.package)))
      (b "XF86AudioMicMute" (sound "--toggle-mic"))
      (b "XF86AudioMute" (sound "--toggle-vol"))
      (b "SHIFT + XF86AudioMute" (hyprstfu "-mute-all"))
      (b "XF86AudioLowerVolume" (sound "--dec"))
      (b "XF86AudioRaiseVolume" (sound "--inc"))
      (b "${mainMod} + XF86AudioRaiseVolume" (sound "--inc --unleashed"))
      (b "XF86MonBrightnessDown" (brightness "--dec"))
      (b "XF86MonBrightnessUp" (brightness "--inc"))
      (b "${mainMod} + Q" (dspExec (toString vicinaeApps)))
      (b "${mainMod} + SHIFT + E" (dspExec (lib.getExe pkgs.bemoji)))
      (b "${mainMod} + SHIFT + R" (dspExec "${hyprctlCmd} reload"))
      (b "${mainMod} + M" (dspExec (lib.getExe pkgs.hyprstfu)))
      (b "${mainMod} + SHIFT + M" (hyprstfu "-unmute-all"))
      (b "${mainMod} + SHIFT + XF86AudioLowerVolume" (hyprstfu "-volume 5-"))
      (b "${mainMod} + SHIFT + XF86AudioRaiseVolume" (hyprstfu "-volume 5+"))

      (b "${mainMod} + SHIFT + Print" (dspExec (withMesaEgl "${lib.getExe' pkgs.util-linux "flock"} -no \"$XDG_RUNTIME_DIR/hyprscreenshot.lock\" ${lib.getExe pkgs.hyprscreenshot} --notify")))
      (b "${mainMod} + Print" (dspExec "${grimblastCmd} --notify copy active"))
      (b "Print" (dspExec (toString hyprPrintScreen)))
      (b "${mainMod} + SHIFT + C" (dspExec "${vicinaeCmd} deeplink vicinae://launch/clipboard/history"))
      (b "${mainMod} + C" (clip "C" "CTRL SHIFT"))
      (b "${mainMod} + V" (clip "V" "CTRL SHIFT"))
      (b "${mainMod} + X" (clip "X" "CTRL"))

      (b "CTRL + SHIFT + braceleft" (dspExec (pctlFallback "position 5-")))
      (b "CTRL + SHIFT + braceright" (dspExec (pctlFallback "position 5+")))
      (b "${mainMod} + SHIFT + braceright" (dspExec (pctlFallback "next")))
      (b "${mainMod} + SHIFT + braceleft" (dspExec (pctlFallback "previous")))
      (b "${mainMod} + Pause" (dspExec "${pctlCmd} play-pause --player=spotify"))
      (b "${mainMod} + Delete" (dspExec "${pctlCmd} play-pause --all-players --ignore-player=spotify"))

      (bm "${mainMod} + mouse:272" (dsp "window.drag()"))
      (bm "${mainMod} + mouse:273" (dsp "window.resize()"))
    ];
}
