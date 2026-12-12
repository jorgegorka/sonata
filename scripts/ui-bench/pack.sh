set -eu
touch src/main.rs
cargo build --locked --release
mkdir -p Probe.app/Contents/MacOS
cp target/release/sonata-probe Probe.app/Contents/MacOS/probe
echo '<plist version="1.0"><dict><key>CFBundleExecutable</key><string>probe</string><key>CFBundleIdentifier</key><string>local.sonata.probe</string><key>CFBundleName</key><string>Probe</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>' >Probe.app/Contents/Info.plist
codesign --force --sign - Probe.app
