{config, ...}: {
  services.ntfy-sh = {
    enable = true;
    settings = {
      listen-http = ":2586";
      base-url = "http://${config.networking.hostName}:2586";
      # forwards poll_request to ntfy.sh so APNs can wake the iOS app (see docs.ntfy.sh known-issues)
      upstream-base-url = "https://ntfy.sh";

      auth-default-access = "deny-all";
      auth-access = map (topic: "*:${topic}:wo") ["ssh" "agents" "notifications" "nyx" "skinner"];
    };
  };

  networking.firewall.interfaces."tailscale0".allowedTCPPorts = [2586];
}
