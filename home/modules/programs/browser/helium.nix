{inputs, ...}: {
  imports = [inputs.helium.homeModules.default];

  programs.helium-browser = {
    enable = true;

    commandLineArgs = [
      "--restore-last-session=false"
      "--enable-logging=stderr"
      "--extension-mime-request-handling=always-prompt-for-install"
      "--no-default-browser-check"
      "--enable-zero-copy"
      "--disable-sync-preferences"
      "--ignore-gpu-blocklist"
      "--enable-features=WaylandWindowDecorations,WebRTCPipeWireCapturer,AcceleratedVideoDecodeLinuxGL"
      "--enable-parallel-downloading"
      "--disable-session-crashed-bubble"
    ];

    extensions = [
      {id = "ficfmibkjjnpogdcfhfokmihanoldbfe";}
      {id = "dffbjiomnajbmlhjelpipfldgkijdemn";}
      {id = "ldpochfccmkkmhdbclfhpagapcfdljkj";}
      {id = "mefhakmgclhhfbdadeojlkbllmecialg";}
    ];

    profiles.default.services.enable = false;
  };
}
