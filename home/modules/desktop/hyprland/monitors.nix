{lib, ...}: let
  toLua = lib.generators.toLua {};

  primary = "eDP-1";

  # A workspace rule's `default` is resolved before monitor.added fires, so a
  # hotplugged screen has to be handed `ext` explicitly.
  extWorkspace = ''
    local function claim_ext(m, hotplug)
      if m.name == ${toLua primary} then
        return
      end

      hl.workspace_rule({ workspace = "name:ext", monitor = m.name, default = true })

      if not hotplug then
        return
      end

      if hl.get_workspace("name:ext") ~= nil then
        hl.dispatch(hl.dsp.workspace.move({ workspace = "name:ext", monitor = m.name }))
        return
      end

      local prev = hl.get_active_monitor()
      hl.dispatch(hl.dsp.focus({ workspace = "name:ext" }))
      if prev ~= nil then
        hl.dispatch(hl.dsp.focus({ monitor = prev.name }))
      end
    end

    for _, m in ipairs(hl.get_monitors()) do
      claim_ext(m, false)
    end

    hl.on("monitor.added", function(m)
      claim_ext(m, true)
    end)
  '';

  primaryMonitor = {
    output = primary;
    mode = "1920x1080@144";
    position = "0x0";
    scale = 1;
  };

  primaryOnBattery = ''
    local on_ac = nil

    local function follow_ac()
      local f = io.open("/sys/class/power_supply/ACAD/online")
      if f == nil then
        return
      end

      local online = f:read("l") == "1"
      f:close()

      if online == on_ac then
        return
      end
      on_ac = online

      local monitor = ${toLua primaryMonitor}
      if not online then
        monitor.mode = "1920x1080@60"
      end
      hl.monitor(monitor)
    end

    follow_ac()
    hl.timer(follow_ac, { timeout = 2000, type = "repeat" })
  '';
in {
  wayland.windowManager.hyprland = {
    extraConfig = extWorkspace + primaryOnBattery;

    settings.monitor = [
      primaryMonitor
      {
        output = "";
        mode = "1920x1080@60";
        position = "auto-right";
        scale = 1;
      }
    ];
  };
}
