{
  config,
  lib,
  ...
}: let
  toLua = lib.generators.toLua {};

  dropClasses = lib.concatMapStringsSep ", " (drop: toLua drop.class) (lib.reverseList (lib.attrValues config.programs.hyprdrop.drops));
in {
  wayland.windowManager.hyprland = {
    settings.window_rule = [
      {
        name = "little-zen-float";
        match = {
          class = "^zen-beta$";
          initial_title = "^Little Zen$";
        };
        float = true;
      }
    ];

    extraConfig = ''
      local function raise_drops(w, focus)
        if w == nil or w.initial_title ~= "Little Zen" then
          return
        end

        for _, class in ipairs({ ${dropClasses} }) do
          local drop = hl.get_window("class:^" .. class .. "$")
          if drop ~= nil and drop.workspace ~= nil and not drop.workspace.special then
            hl.dispatch(hl.dsp.window.alter_zorder({ mode = "top", window = drop }))
            if focus then
              hl.dispatch(hl.dsp.focus({ window = drop }))
            end
          end
        end
      end

      hl.on("window.open", function(w)
        raise_drops(w, true)
      end)
      hl.on("window.active", function(w)
        raise_drops(w, false)
      end)
      hl.bind("mouse:272", function()
        raise_drops(hl.get_active_window(), false)
      end, { release = true, non_consuming = true })
    '';
  };
}
