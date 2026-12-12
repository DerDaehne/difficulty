{
  description = "difficulty: compiler `dif`";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAll = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      devShells = forAll (pkgs: {
        default = pkgs.mkShell {
          # gcc first: it stays `cc`; clang is for the tests that check the C with both
          packages = with pkgs; [ cargo rustc clippy rustfmt gcc clang ];
        };
      });
    };
}
