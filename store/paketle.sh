#!/usr/bin/env bash
# Derlenmiş mwt.exe'den Microsoft Store paketini (target/store/mwt.msix) yapar.
# Windows SDK ister. Kimlik bilgileri Partner Center'daki "Product identity" sayfasından gelir;
# verilmezse yalnızca denemeye yarayan bir kimlik kullanılır.
set -euo pipefail
cd "$(dirname "$0")/.."
name="${STORE_NAME:-mWT.Deneme}"
publisher="${STORE_PUBLISHER:-CN=mWT Deneme}"
publisher_name="${STORE_PUBLISHER_NAME:-mWT Deneme}"
title="${STORE_TITLE:-mWT}"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
sdk="$(ls -d "/c/Program Files (x86)/Windows Kits/10/bin/"10.*/x64 | sort -V | tail -1)"
out=target/store
rm -rf "$out"
mkdir -p "$out/paket"
cp target/release/mwt.exe LICENSE THIRD-PARTY.txt "$out/paket/"
cp -r store/Assets "$out/paket/"
sed -e "s|{NAME}|$name|; s|{PUBLISHER}|$publisher|; s|{PUBLISHER_NAME}|$publisher_name|; s|{TITLE}|$title|g; s|{VERSION}|$version|" \
  store/AppxManifest.xml > "$out/paket/AppxManifest.xml"
export MSYS_NO_PATHCONV=1 MSYS2_ARG_CONV_EXCL='*'
cd "$out"
"$sdk/makepri.exe" createconfig /cf priconfig.xml /dq en /pv 10.0.0 /o
# Kaynaklar tek dosyada kalsın; ayrı ayrı bölünmüş hali yalnızca paket demetleri içindir.
sed -i '/<packaging>/,/<\/packaging>/d' priconfig.xml
"$sdk/makepri.exe" new /pr paket /cf priconfig.xml /mn paket\\AppxManifest.xml /of paket\\resources.pri /o
"$sdk/makeappx.exe" pack /d paket /p mwt.msix /o
