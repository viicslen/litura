{
  inputs.nixpkgs.url = "nixpkgs";
  outputs = { nixpkgs, ... }:
    let pkgs = nixpkgs.legacyPackages.x86_64-linux; in {
      devShells.x86_64-linux.default = pkgs.mkShell {
        packages = with pkgs; [ cargo rustc rustfmt clippy cmake ninja pkg-config ];
        LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (with pkgs; [
          alsa-lib at-spi2-atk at-spi2-core atk cairo cups dbus expat glib gtk3 libdrm libgbm libGL
          libxkbcommon nspr nss pango systemd vulkan-loader wayland
          libx11 libxcb libxcomposite libxdamage libxext libxfixes libxrandr
        ]);
      };
    };
}
