{pkgs, ...}: let
  wl-copy = "${pkgs.wl-clipboard}/bin/wl-copy";
in {
  home.packages = [pkgs.imagemagick];

  programs.imv = {
    enable = true;
    settings = {
      options = {
        overlay_font = "Cascadia Code:11";
        overlay_position_bottom = true;
        overlay_text = "[\${imv_current_index}/\${imv_file_count}] \${imv_width}x\${imv_height} \${imv_scale}% \${imv_current_file}";
        title_text = "imv - \$(basename \"\${imv_current_file}\")";
      };

      binds = {
        "<Shift+R>" = "rotate by -90";
        "<Ctrl+h>" = "flip horizontal";
        "<Ctrl+v>" = "flip vertical";
        y = "exec ${wl-copy} < \"$imv_current_file\"";
        "<Shift+Y>" = "exec printf %s \"$imv_current_file\" | ${wl-copy}";
        e = "exec gimp \"$imv_current_file\"";
        "<Shift+W>" = "exec awww img \"$imv_current_file\"";
        "<Delete>" = "exec ${pkgs.glib}/bin/gio trash \"$imv_current_file\"; close";
      };
    };
  };

  xdg.mimeApps = let
    heliumDesktop = "helium.desktop";

    defaultApps = {
      "image/*" = ["imv.desktop"];
      "image/gif" = ["imv.desktop"];
    };

    unsetHelium = builtins.mapAttrs (_: _: [heliumDesktop]) defaultApps;
  in {
    defaultApplications = defaultApps;

    associations = {
      added = defaultApps;
      removed = unsetHelium;
    };
  };
}
