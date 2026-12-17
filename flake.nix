{
  description = "Radicle's graphical interfaces";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/release-26.05";
    flake-utils.url = "github:numtide/flake-utils";

    crane.url = "github:ipetkov/crane";

    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = {
    self,
    nixpkgs,
    flake-utils,
    crane,
    rust-overlay,
    ...
  }:
    {
      nixosModules.radicle-explorer = {
        config,
        lib,
        pkgs,
        ...
      }: {
        options.services.radicle-explorer.enable = lib.mkEnableOption "Local radicle web interface";
        config = lib.mkIf config.services.radicle-explorer.enable {
          services.nginx = {
            enable = true;
            virtualHosts.localhost = {
              listen = [
                {
                  addr = "127.0.0.1";
                  port = 4433;
                  ssl = false;
                }
              ];
              rejectSSL = true;
              locations = {
                "/" = {
                  index = "index.html";
                  root = self.packages.${pkgs.stdenv.hostPlatform.system}.radicle-explorer;
                  extraConfig = ''
                    try_files $uri $uri/ /index.html;
                  '';
                };
              };
            };
          };
        };
      };
    }
    // (flake-utils.lib.eachDefaultSystem (system: let
      pkgs = import nixpkgs {
        inherit system;
        overlays = [(import rust-overlay)];
      };

      explorer = pkgs.callPackage ./explorer/nix {
        inherit crane;
        version = "nix-" + (self.shortRev or self.dirtyShortRev or "unknown");
        gitHead = self.rev or self.dirtyRev or null;
      };

      radicle-desktop = pkgs.callPackage ./desktop/nix/radicle-desktop.nix {
        gitHead = self.rev or self.dirtyRev or null;
      };
    in {
      formatter = pkgs.alejandra;

      packages = {
        inherit (explorer) radicle-httpd radicle-search radicle-explorer;
        inherit radicle-desktop;
      };

      checks = {
        radicle-httpd = explorer.radicle-httpd.overrideAttrs {doCheck = true;};
        radicle-search = explorer.radicle-search.overrideAttrs {doCheck = true;};
        radicle-explorer = explorer.radicle-explorer.overrideAttrs {doCheck = true;};
        radicle-desktop = radicle-desktop.overrideAttrs {doCheck = true;};
      };

      devShells = {
        explorer = pkgs.mkShell {
          packages = with pkgs; [
            cargo-watch
            nodejs_24
            rust-analyzer
            explorer.rustToolchain
          ];
        };

        desktop = pkgs.mkShell {
          inputsFrom = [self.checks.${system}.radicle-desktop];
          packages = with pkgs; [
            cargo-watch
            cargo-nextest
            ripgrep
            rust-analyzer
          ];
          env = radicle-desktop.env;
        };
      };
    }));
}
