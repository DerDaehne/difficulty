{
  description = "difficulty: compiler `dif`";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAll = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAll (pkgs: {
        default = pkgs.rustPlatform.buildRustPackage {
          pname = "dif";
          version = (nixpkgs.lib.importTOML ./Cargo.toml).package.version;
          src = self;
          cargoLock.lockFile = ./Cargo.lock;
          # the tests run on GitHub, inside the shell below
          doCheck = false;
          nativeBuildInputs = [ pkgs.makeWrapper ];
          # at the end of PATH: a C compiler of the user goes first
          postInstall = ''
            wrapProgram $out/bin/dif --suffix PATH : ${pkgs.gcc}/bin
            install -Dm644 LICENSE $out/share/licenses/dif/LICENSE
            install -Dm644 mbedtls/src/LICENSE $out/share/licenses/dif/LICENSE-mbedtls
          '';
          meta = {
            description = "Compiler for the difficulty programming language";
            homepage = "https://github.com/DerDaehne/difficulty";
            license = with nixpkgs.lib.licenses; [ mit asl20 ];
            mainProgram = "dif";
          };
        };
      });

      devShells = forAll (pkgs: {
        default = pkgs.mkShell {
          # gcc first: it stays `cc`; clang and tcc are for the tests that check the C with all; openssl
          # is the server of the https tests
          packages = with pkgs; [ cargo rustc clippy rustfmt gcc clang tinycc.out openssl ];
        };
      });
    };
}
