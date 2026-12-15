#!/bin/bash
set -euo pipefail
case "$(uname -s)-$(uname -m)" in
Linux-x86_64) target=linux-amd64; digest=24cadd90f6907ea0c5786a7dd61a3bfc1aa6b6fd0c4455fcf8737b57f6018f33 ;;
Darwin-arm64) target=darwin-arm64; digest=eabde74438348b7e4566515eb76a7b575578fd38578189ecbd98586e50c462b5 ;;
Darwin-x86_64) target=darwin-amd64; digest=fd04b6a862e146e63d0669d2f94d390e128023a6a0290f25a16f243457d1a4c6 ;;
*) exit 1 ;;
esac
name="sing-box-1.14.9-$target"
curl --fail --location --retry 3 "https://github.com/SagerNet/sing-box/releases/download/v1.14.9/$name.tar.gz" -o engine.tar.gz
echo "$digest  engine.tar.gz" | shasum -a 256 -c -
tar xzf engine.tar.gz
mkdir -p root/opt/splitter dist
cp "$name/sing-box" "$name/LICENSE" ../LICENSE-Lucide.txt root/opt/splitter/
install -m 755 target/release/splitter-unix root/opt/splitter/splitter
install -m 755 launch.sh root/opt/splitter/launch
(cd root/opt/splitter && ./splitter --check)
if [[ $target == linux-* ]]; then
  mkdir -p root/DEBIAN root/usr/share/applications root/usr/share/pixmaps
  cp control root/DEBIAN/
  cp splitter.desktop root/usr/share/applications/
  cp ../assets/Splitter.png root/usr/share/pixmaps/splitter.png
  dpkg-deb --build --root-owner-group root dist/Splitter-ubuntu-amd64.deb
  sudo dpkg -i dist/*.deb
  timeout 45 xvfb-run -a /opt/splitter/splitter --smoke
else
  app=root/Applications/Splitter.app
  mkdir -p "$app/Contents/MacOS"
  cp Info.plist "$app/Contents/"
  install -m 755 target/release/splitter-unix "$app/Contents/MacOS/Splitter"
  codesign --force -s - "$app"
  pkgbuild --root root --install-location / --identifier com.sajadath.splitter.preview --version 0.7.0 --ownership recommended "dist/Splitter-$target.pkg"
  sudo installer -pkg "dist/Splitter-$target.pkg" -target /
  perl -e 'alarm 45; exec @ARGV' /Applications/Splitter.app/Contents/MacOS/Splitter --smoke
fi

