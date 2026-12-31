{
  inputs.nixpkgs.url = "nixpkgs";
  outputs = { self, nixpkgs }:
    let
      pkgs = nixpkgs.legacyPackages.x86_64-linux;
      litura = pkgs.callPackage ./packaging/package.nix { };
    in {
      packages.x86_64-linux.default = litura;
      checks.x86_64-linux = {
        inherit litura;
        clippy = litura.overrideAttrs (old: {
          pname = "litura-clippy";
          nativeBuildInputs = old.nativeBuildInputs ++ [ pkgs.clippy ];
          buildPhase = "runHook preBuild; cargo clippy --release --all-targets --offline -- -D warnings";
          doCheck = false;
          installPhase = "touch $out";
          postFixup = "";
        });
        fmt = pkgs.runCommand "litura-fmt" { nativeBuildInputs = with pkgs; [ cargo rustfmt ]; } ''
          cd ${self}
          cargo fmt --check
          touch $out
        '';
      };
      apps.x86_64-linux.update = {
        type = "app";
        program = pkgs.lib.getExe (pkgs.writeShellApplication {
          name = "update";
          runtimeInputs = with pkgs; [ cargo curl gh git jq ];
          text = builtins.readFile ./scripts/update.sh;
        });
        meta.description = "Raise Chromium to the newest stable version with a matching engine";
      };
      devShells.x86_64-linux.default = pkgs.mkShell {
        packages = with pkgs; [ cargo rustc rustfmt clippy cmake ninja pkg-config ];
        LD_LIBRARY_PATH = litura.libraries;
        CEF_PATH = litura.engine;
        shellHook = litura.preBuild;
      };
    };
}
