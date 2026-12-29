{ lib, stdenvNoCC, fetchurl }:
lib.mapAttrs (name: source: stdenvNoCC.mkDerivation {
  name = "litura-engine-${name}";
  src = fetchurl source;
  # The layout that download-cef makes of the archive.
  installPhase = ''
    mv Release $out
    mv Resources/* CMakeLists.txt CREDITS.html cmake include libcef_dll $out
    echo "{\"type\":\"minimal\",\"name\":\"$sourceRoot.tar.bz2\",\"sha1\":\"\"}" > $out/archive.json
  '';
  dontFixup = true;
}) (lib.importJSON ./engines.json)
