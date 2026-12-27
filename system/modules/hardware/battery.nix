{
  config,
  pkgs,
  host,
  user,
  ...
}: let
  batteryPath = "/sys/class/power_supply/BAT1";
  thresholdFile = "${batteryPath}/charge_control_end_threshold";

  safeLimit = builtins.toString host.batteryThreshold;
  writeThreshold = "${pkgs.coreutils}/bin/tee ${thresholdFile}";

  batlimit = pkgs.writeShellApplication {
    name = "batlimit";
    runtimeInputs = [pkgs.coreutils];
    text = ''
      current="$(cat ${thresholdFile})"
      target="''${1-}"

      if [ -z "$target" ]; then
        if [ "$current" = "${safeLimit}" ]; then
          target="100"
        else
          target="${safeLimit}"
        fi
      fi

      case "$target" in
        "" | *[!0-9]*)
          echo "batlimit: expected a number, got '$target'" >&2
          exit 1
          ;;
      esac

      if [ "$target" -lt 1 ] || [ "$target" -gt 100 ]; then
        echo "batlimit: limit must be between 1 and 100" >&2
        exit 1
      fi

      printf '%s\n' "$target" | sudo -n ${writeThreshold} >/dev/null
      printf 'charge limit: %s%% -> %s%%\n' "$current" "$target"
    '';
  };
in {
  environment.systemPackages = [batlimit];

  security.sudo.extraRules = [
    {
      users = [user.alias];
      commands = [
        {
          command = writeThreshold;
          options = ["NOPASSWD"];
        }
      ];
    }
  ];

  environment.interactiveShellInit = ''
    batty() {
      printf '%s%% (%s), limit %s%%\n' \
        "$(cat ${batteryPath}/capacity)" \
        "$(cat ${batteryPath}/status)" \
        "$(cat ${thresholdFile})"
    }
  '';

  services.watt = {
    enable = host.isLaptop;
    extraFlags = ["--quiet" "--config" "${config.environment.etc."watt.toml".source}"];
    # Replaces watt's default rules: the one above 85 °C drops the CPU to 1.4 GHz
    # and back every few seconds. In game, 3.2 GHz already throttles.
    settings.rule = [
      {
        name = "base";
        priority = 0;
        cpu.governor = "powersave";
        cpu.energy-performance-preference = "balance_performance";
        # Fans need cleaning if all cores at this cap near 80 °C (68 °C when clean).
        cpu.frequency-mhz-maximum = 2800.0;
        # Never false in a rule: the kernel then reports a 2.3 GHz hardware
        # maximum and watt exits. Recover: intel_pstate/no_turbo=0, restart watt.
        cpu.turbo = true;
        power.platform-profile = "balanced";
      }
      {
        name = "sustained-load";
        priority = 10;
        "if" = {
          value.cpu-usage-since = "10sec";
          is-more-than = 0.5;
        };
        power.platform-profile = "performance";
      }
      {
        name = "battery";
        priority = 20;
        "if" = "?discharging";
        cpu.energy-performance-preference = "power";
        cpu.frequency-mhz-maximum = 1800.0;
        power.platform-profile = "balanced";
      }
    ];
  };

  services.logind.settings.Login.HandleLidSwitch = "ignore";
  services.logind.settings.Login.HandleLidSwitchExternalPower = "ignore";

  systemd.services.battery-charge-threshold = {
    enable = host.isLaptop;
    description = "Set the battery charge threshold";

    serviceConfig = {
      Type = "oneshot";
      ExecStart = pkgs.writeShellScript "battery-charge-threshold" ''
        echo ${safeLimit} >${thresholdFile}
      '';
    };

    after = ["suspend.target" "hibernate.target" "hybrid-sleep.target"];
    wantedBy = ["multi-user.target" "suspend.target" "hibernate.target" "hybrid-sleep.target"];
  };
}
