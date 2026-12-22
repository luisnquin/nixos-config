{lib, ...}: let
  inherit (lib.generators) mkLuaInline;
  toLua = lib.generators.toLua {};

  pinentryClass = "ghostty.pinentry-gate";

  onPinentry = event: body: {
    _args = [
      event
      (mkLuaInline ''
        function(w)
          if w.class == ${toLua pinentryClass} then
            ${body}
          end
        end
      '')
    ];
  };
in {
  wayland.windowManager.hyprland.settings = {
    window_rule = [
      {
        name = "pinentry-gate";
        match = {class = "^${lib.escapeRegex pinentryClass}$";};
        fullscreen = true;
        stay_focused = true;
        suppress_event = "fullscreen maximize";
      }
    ];

    on = [
      (onPinentry "window.open" ''hl.dispatch(hl.dsp.submap("pinentry"))'')
      (onPinentry "window.close" ''hl.dispatch(hl.dsp.submap("reset"))'')
    ];

    define_submap = [
      {
        _args = [
          "pinentry"
          (mkLuaInline ''
            function()
              hl.bind("SUPER + SHIFT + W", hl.dsp.window.close())
            end
          '')
        ];
      }
    ];
  };
}
