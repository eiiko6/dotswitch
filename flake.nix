{
    description = "A simple Rust executable";

    inputs = {
        nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
        rust-overlay.url = "github:oxalica/rust-overlay";
    };

    outputs =
        { nixpkgs, rust-overlay, ... }:
        let
            system = "x86_64-linux";

            overlays = [ rust-overlay.overlays.default ];

            pkgs = import nixpkgs {
                inherit system overlays;
            };

            rust = pkgs.rust-bin.stable.latest.default;
        in
        {
            packages.${system}.default = pkgs.rustPlatform.buildRustPackage {
                pname = "dotswitch";
                version = "0.1.0";

                src = ./.;

                cargoLock = {
                    lockFile = ./Cargo.lock;
                };

                nativeBuildInputs = [
                    rust
                ];
            };

            devShells.default = pkgs.mkShell {
                packages = [
                    rust
                    pkgs.cargo
                    pkgs.rust-analyzer
                ];
            };
        };
}
