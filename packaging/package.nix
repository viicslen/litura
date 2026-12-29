{
  lib, stdenv, rustPlatform, callPackage, makeBinaryWrapper, pkg-config, librsvg, python3, aws-lc, sqlite, xdg-utils, gsettings-desktop-schemas,
  alsa-lib, at-spi2-core, cairo, cups, dbus, expat, glib, gtk3, libdrm, libgbm, libGL, libva, libxkbcommon, nspr, nss, pango,
  systemd, vulkan-loader, wayland, libx11, libxcb, libxcomposite, libxdamage, libxext, libxfixes, libxrandr,
  engines ? callPackage ./engines.nix { },
  engine ? engines.codecs,
}:
let
  cefVersion = lib.last (lib.splitString "+" (lib.findFirst (package: package.name == "cef-dll-sys") null
    (lib.importTOML ../Cargo.lock).package).version);
  libraries = lib.makeLibraryPath [
    alsa-lib at-spi2-core cairo cups dbus expat glib gtk3 libdrm libgbm libGL libva libxkbcommon nspr nss pango
    systemd vulkan-loader wayland libx11 libxcb libxcomposite libxdamage libxext libxfixes libxrandr sqlite stdenv.cc.cc
  ];
in
rustPlatform.buildRustPackage {
  pname = "litura";
  inherit ((lib.importTOML ../Cargo.toml).package) version;
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [ ../Cargo.toml ../Cargo.lock ../build.rs ../src ];
  };
  cargoLock.lockFile = ../Cargo.lock;
  nativeBuildInputs = [ makeBinaryWrapper pkg-config librsvg python3 ];
  # nixpkgs makes crates use these instead of their own copies. aws-lc is only for cef-dll-sys's downloader.
  buildInputs = [ aws-lc sqlite ];

  env.CEF_PATH = engine;
  env.LD_LIBRARY_PATH = libraries;

  # Otherwise cef-dll-sys accepts an older engine, or downloads one without H.264. The dev shell runs this too.
  preBuild = ''
    grep -Eqs '"name": *"cef_binary_${lib.escapeRegex cefVersion}\+' ${engine}/archive.json || {
      echo "Cargo.lock needs the engine of CEF ${cefVersion}, but this is another one: ${engine}" >&2
      exit 1
    }
  '';

  installPhase = ''
    install -D -t $out/libexec/litura target/*/release/litura
    cp -r --no-preserve=mode ${engine}/{*.so*,*.pak,*.bin,icudtl.dat,vk_swiftshader_icd.json,locales} $out/libexec/litura
    for size in 64 128 256; do rsvg-convert -w $size ${./litura.svg} -o icon-$size.png; done
    python3 ${./logo.py} $out/libexec/litura/resources.pak icon-{64,128,256}.png
    install -Dm644 ${./litura.desktop} $out/share/applications/litura.desktop
    install -Dm644 ${./litura.svg} $out/share/icons/hicolor/scalable/apps/litura.svg
    # Programs that the browser opens inherit these, so they name no libraries. GTK's file dialog needs the schemas.
    makeWrapper $out/libexec/litura/litura $out/bin/litura \
      --set CHROME_DESKTOP litura.desktop \
      --suffix PATH : ${lib.makeBinPath [ xdg-utils ]} \
      --suffix XDG_DATA_DIRS : ${gtk3}/share/gsettings-schemas/${gtk3.name}:${gsettings-desktop-schemas}/share/gsettings-schemas/${gsettings-desktop-schemas.name}
  '';
  stripAllList = [ "libexec" ];
  postFixup = ''
    patchelf --set-rpath '$ORIGIN:${libraries}' $out/libexec/litura/{litura,*.so*}
  '';
  # Only needed to build, and too large to install twice.
  disallowedReferences = [ engine ];

  passthru = { inherit engine engines libraries; };
  meta = {
    description = "Light personal browser";
    mainProgram = "litura";
    platforms = [ "x86_64-linux" ];
  };
}
