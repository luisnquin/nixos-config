{
  config,
  inputs,
  system,
  lib,
  ...
}: let
  cfg = config.programs.nib;
in {
  options.programs.nib = {
    enable = lib.mkEnableOption "nib, a Nix linter and language server";
    package = lib.mkOption {
      type = lib.types.package;
      default = inputs.nib.packages.${system}.default;
      defaultText = lib.literalExpression "inputs.nib.packages.${system}.default";
      description = "The nib package to use.";
    };
  };

  config = lib.mkIf cfg.enable {
    home.packages = [cfg.package];
  };
}
