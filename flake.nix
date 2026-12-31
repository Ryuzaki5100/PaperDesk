{
  description = "A small desktop that lives in a terminal";

  # finished programs, from .github/workflows/build.yml
  nixConfig = {
    extra-substituters = [ "https://ryuzaki5100.github.io/PaperDesk" ];
    extra-trusted-public-keys = [ "paperdesk-1:bXZqAhwYLoBNwX8YVoUgozvGBmewopa362NtiVvesJI=" ];
  };

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      systems = [ "aarch64-linux" "x86_64-linux" "aarch64-darwin" ];
      each = f: nixpkgs.lib.genAttrs systems (s: f nixpkgs.legacyPackages.${s});
    in {
      packages = each (pkgs: rec {
        default = paperdesk;
        paperdesk = pkgs.callPackage ./nix/package.nix { };
      });
      devShells = each (pkgs: {
        default = pkgs.mkShell { packages = with pkgs; [ cargo rustc clippy rustfmt ]; };
        # for test/hand.py: a terminal in a script
        test = pkgs.mkShell { packages = [ (pkgs.python3.withPackages (p: [ p.pillow p.numpy ])) ]; };
      });
      homeManagerModules.default = import ./nix/home.nix self;
    };
}
