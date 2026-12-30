#!/bin/bash
# Monta o YT-dlp-GUI.app (o formato de app do Mac) e compacta num .zip.
#
# Uso, no Mac, depois do "cargo build --release":
#   .github/empacotar_mac.sh saida/YT-dlp-GUI-macOS.zip
#
# Um .app é só uma pasta com o executável, o ícone e um Info.plist que descreve o app.
set -euo pipefail

zip="$1"
version=$(sed -n 's/^version = "\([^"]*\)".*/\1/p' Cargo.toml | head -1)
app=target/YT-dlp-GUI.app

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$(dirname "$zip")"
cp target/release/YT-dlp-GUI "$app/Contents/MacOS/"
cp assets/icon.icns "$app/Contents/Resources/"

# O macOS só aceita números em CFBundleShortVersionString (3.0.0-beta.1 vira 3.0.0)
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>YT-dlp-GUI</string>
    <key>CFBundleDisplayName</key><string>YT-dlp-GUI</string>
    <key>CFBundleIdentifier</key><string>io.github.caioc29.ytdlpgui</string>
    <key>CFBundleExecutable</key><string>YT-dlp-GUI</string>
    <key>CFBundleIconFile</key><string>icon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>${version%%-*}</string>
    <key>CFBundleVersion</key><string>${version%%-*}</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
plutil -lint "$app/Contents/Info.plist"

# Assinatura local e gratuita. Não evita o aviso do macOS (só a paga evita), mas sem ela os
# Macs com chip Apple nem abrem o app
codesign --force --sign - "$app"
codesign --verify --strict "$app"

# O ditto compacta mantendo o que o macOS precisa
rm -f "$zip"
ditto -c -k --keepParent "$app" "$zip"
