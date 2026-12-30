{
  config,
  inputs,
  lib,
  libx,
  pkgs,
  user,
  ...
}: let
  sshNotify = libx.notify.ntfy.send {
    host = config.services.ntfy-sh.settings.base-url;
    topic = "ssh";
    title = config.networking.hostName;
    message = "New SSH connection!";
  };

  pqKex = [
    "mlkem768x25519-sha256"
    "sntrup761x25519-sha512"
    "sntrup761x25519-sha512@openssh.com"
  ];

  agentFeedKey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIDGe8bGhOGNFhaA17VPnCREu2ZW35Q4Z6yhKrLpksWci";
in {
  programs.mosh.enable = true;

  # Lets chimera's monitor show the herdr agents. herdr's own socket can type
  # into panes, so it never leaves this host; the key only gets the feed.
  users.users.${user.alias}.openssh.authorizedKeys.keys = [
    ''restrict,from="100.64.0.0/10,fd7a:115c:a1e0::/48",command="HERDR_SOCKET_PATH=/home/${user.alias}/.config/herdr/sessions/hub/herdr.sock ${lib.getExe pkgs.herdr-radar} feed" ${agentFeedKey} agent-feed@chimera''
  ];

  programs.ssh.kexAlgorithms = pqKex;

  # Private client entries go in the deliberately unmanaged, mutable ~/.ssh/config;
  # only what is fine to publish belongs here in /etc/ssh/ssh_config.
  programs.ssh.extraConfig = ''
    Host rose
      User luisnquin

    Host chimera chimera.local
      Port 998
      User luisnquin

    Host turing turing.local
      Port 963
      User luisnquin

    Match localuser ${user.alias}
      ControlMaster auto
      ControlPath /run/user/%i/ssh-%C
      ControlPersist 10m
  '';

  networking.firewall.interfaces."tailscale0".allowedTCPPorts = config.services.openssh.ports;

  environment = {
    systemPackages = with pkgs; [
      fast-ssh
    ];

    shellAliases = {
      fssh = "fast-ssh";
    };

    interactiveShellInit = ''
      ssh_count() {
        local inbound outbound

        inbound="$(
          who | awk '$2 ~ /^pts\// && $NF ~ /^\(/ { n++ } END { print n+0 }'
        )"

        outbound="$(
          pgrep -u "$USER" -x ssh | wc -l
        )"

        printf "SSH inbound : %s\n" "$inbound"
        printf "SSH outbound: %s\n" "$outbound"
      }

      ssh_unlock() {
        ssh -T git@github.com
      }
    '';
  };

  environment.etc = {
    "ssh/ssh-banner".text = ''
      It's true, you can never eat a pet you name
    '';

    "ssh/sshrc" = {
      mode = "0755";
      text = ''
        #!${pkgs.runtimeShell}

        [ "$USER" = chi-builder ] && exit 0
        # Reconnects on every monitor replug and every resume.
        grep -qsF "${agentFeedKey}" "$SSH_USER_AUTH" && exit 0

        client_ip="''${SSH_CONNECTION%% *}"
        state_dir="''${XDG_RUNTIME_DIR:-/tmp}/sshrc-ntfy"
        stamp="$state_dir/$client_ip"

        mkdir -p "$state_dir"

        now="$(date +%s)"
        last="$(cat "$stamp" 2>/dev/null || echo 0)"

        if [ "$((now - last))" -ge 10 ]; then
          echo "$now" > "$stamp"

          ${sshNotify}
        fi
      '';
    };
  };

  services = {
    openssh = {
      enable = true;
      ports = [
        357
      ];
      openFirewall = false;
      authorizedKeysInHomedir = false;

      settings = {
        Banner = "/etc/ssh/ssh-banner";
        PasswordAuthentication = false;
        KbdInteractiveAuthentication = false;
        AuthenticationMethods = "publickey";
        PubkeyAuthentication = "yes";
        ChallengeResponseAuthentication = "no";
        PermitRootLogin = "no";
        MaxAuthTries = 3;
        LoginGraceTime = 20;
        AllowUsers = [user.alias];
        X11Forwarding = false;
        AllowAgentForwarding = false;
        ExposeAuthInfo = true;
        ClientAliveCountMax = 3;
        ClientAliveInterval = 60;
        KexAlgorithms = pqKex ++ ["ecdh-sha2-nistp384"];
      };

      extraConfig = ''
        PerSourcePenalties crash:3600s authfail:3600s max:86400s
        PerSourcePenaltyExemptList 100.64.0.0/10,fd7a:115c:a1e0::/48
      '';

      knownHosts = inputs.identity.lib.ssh.nixosKnownHosts;
    };

    endlessh = {
      enable = true;
      port = 22;
      openFirewall = true;
    };

    sshguard = {
      enable = true;
      services = ["sshd"];
      attack_threshold = 50;
      blocktime = 86400;
    };
  };
}
