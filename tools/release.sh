#!/bin/sh
# Builds the mod for others and zips it, in Git Bash on Windows with cargo, cmake, gcc and hemtt on
# the PATH. A normal build has this PC's folder names in it, and with them the user's name.
# "release.sh test" makes a package for trying out, before README.md has the new download link.
set -eu
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' rust/Cargo.toml | head -1)
if [ "${1:-}" = test ]; then
    version=$version-test
elif ! grep -qF "/download/v$version/tfar_voice_$version.zip" README.md; then
    echo "STOP: the download link at the top of README.md isn't for version $version" >&2
    exit 1
elif grep -rn "released yet" README.md CHANGELOG.md docs >&2; then
    echo "STOP: the lines above still say that this version isn't released" >&2
    exit 1
fi
home=$(cygpath -w "$HOME")
home_c=$(cygpath -m "$HOME")
here=$(cygpath -w "$PWD")
here_c=$(cygpath -m "$PWD")

CARGO_ENCODED_RUSTFLAGS=$(printf -- '--remap-path-prefix=%s=home\037--remap-path-prefix=%s=tfar-voice' "$home" "$here")
CFLAGS="-ffile-prefix-map=$home_c=home -ffile-prefix-map=$here_c=tfar-voice"
CARGO_PROFILE_RELEASE_STRIP=symbols
CARGO_TARGET_DIR="$here_c/rust/target/for-others"
export CARGO_ENCODED_RUSTFLAGS CFLAGS CARGO_PROFILE_RELEASE_STRIP CARGO_TARGET_DIR
# The Arma server's DLL without the players' sound, then the two programs.
(cd rust && cargo build --release --locked -p tfar_voice_ext --no-default-features --features bundled-opus)
cp rust/target/for-others/release/tfar_voice.dll tfar_voice_x64.dll
(cd rust && cargo build --release --locked -p tfar_voice_server -p tfar_voice_app --features tfar_voice_app/bundled-opus)
cp rust/target/for-others/release/tfar-voice.exe "TFAR Voice.exe"
cp rust/target/for-others/release/tfar-voice-server.exe "TFAR Voice Server.exe"

hemtt release
rm -rf .hemttout/zip
mkdir -p .hemttout/zip
cp -r .hemttout/release ".hemttout/zip/@tfar_voice"

# Nothing of this PC may be left, neither as plain text nor as Windows' two bytes per letter.
traces() {
    grep -aiF -e "$home" -e "$home_c" -e "$here" -e "$here_c" -e "Users_$(basename "$HOME")" > /dev/null
}
find .hemttout/zip -type f | while read -r file; do
    if traces < "$file" || tr -d '\000' < "$file" | traces; then
        echo "STOP: this PC's folder names are in $file" >&2
        exit 1
    fi
done

zip=.hemttout/tfar_voice_$version.zip
rm -f "$zip"
# Not Compress-Archive: it writes folder names with backslashes, which only Windows understands.
powershell.exe -NoProfile -Command "
    Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
    \$from = (Resolve-Path .hemttout/zip).Path
    \$to = [IO.Compression.ZipFile]::Open((Join-Path \$PWD '$zip'), 'Create')
    Get-ChildItem \$from -Recurse -File | ForEach-Object {
        \$name = \$_.FullName.Substring(\$from.Length + 1).Replace('\\', '/')
        [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile(\$to, \$_.FullName, \$name)
    }
    \$to.Dispose()"
echo "$zip is ready"
