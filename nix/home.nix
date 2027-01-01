# For home-manager. What is set here is where the desktop starts from; what is changed inside it is written to
# ~/.config/paperdesk/settings.toml and goes before it.
self:
{ config, lib, pkgs, ... }:
let
  cfg = config.programs.paperdesk;
  toml = pkgs.formats.toml { };
in {
  options.programs.paperdesk = {
    enable = lib.mkEnableOption "a small desktop that lives in a terminal";
    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
      defaultText = lib.literalMD "the flake's own";
      description = "The package to use.";
    };
    browser = lib.mkOption {
      type = lib.types.nullOr lib.types.package;
      default = null;
      example = lib.literalExpression "config.programs.firefox.finalPackage";
      description = "The browser behind the web windows. Without one, a Firefox that is on the PATH is used, else a Chromium or Chrome.";
    };
    settings = lib.mkOption {
      type = toml.type;
      default = { };
      example = lib.literalExpression ''
        {
          style = "night";
          night.color = "sea";
          themes.sea = { name = "Deep sea"; core = "#d8fff4"; glow = "#1fb6a0"; };
        }
      '';
      description = "The same names as in settings.toml. `desk export` writes what was changed in this form.";
    };
  };
  config = lib.mkIf cfg.enable {
    programs.paperdesk.settings.web.program = lib.mkIf (cfg.browser != null) (lib.mkDefault (lib.getExe cfg.browser));
    home.packages = [ cfg.package ];
    xdg.configFile."paperdesk/nix.toml" = lib.mkIf (cfg.settings != { }) { source = toml.generate "nix.toml" cfg.settings; };
  };
}
