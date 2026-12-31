#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
out="$PWD/target/portable/android"
root="$PWD"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp -R platforms/tests/android-app/. "$work/"
cp sdk/android/gradle.properties "$work/"
mkdir -p "$work/libs" "$work/src/main/assets"
(cd target/portable/fixtures && sha256sum -c ../../../platforms/tests/portable/SHA256SUMS)
cp target/portable/fixtures/{control,number}.nbc "$work/src/main/assets/"
for variant in runtime compiler; do
    cp "$out/$variant/gradle/outputs/aar/negu-release.aar" "$work/libs/$variant.aar"
done
cd "$work"
"${GRADLE:-gradle}" --build-cache --no-daemon --max-workers=1 apkFromRuntime apkFromCompiler
for variant in runtime compiler; do
    dir="$out/$variant/consumer"
    mkdir -p "$dir"
    cp "build/outputs/bundle/${variant}Release/portable-$variant-release.aab" "$dir/app.aab"
    cp "build/outputs/mapping/${variant}Release/mapping.txt" "$dir/"
    unzip -p "build/$variant.apks" universal.apk > "$dir/app.apk"
    "$ANDROID_HOME/build-tools/36.0.0/zipalign" -c -P 16 4 "$dir/app.apk"
    "$ANDROID_HOME/build-tools/36.0.0/apksigner" verify "$dir/app.apk"
    sha256sum "$out/$variant/gradle/outputs/aar/negu-release.aar" "$dir/app.aab" "$dir/app.apk" > "$dir/SHA256SUMS"
done
python3 "$root/platforms/android/check_consumer.py"
