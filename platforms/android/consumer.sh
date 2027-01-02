#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
out="$PWD/target/portable/android"
root="$PWD"
revision=${1:-1}
case "$revision" in
    1) ;;
    2)
        original=$out
        out="$out/revision2"
        for variant in runtime compiler; do
            aar="$variant/gradle/outputs/aar"
            mkdir -p "$out/$aar"
            cp "$original/$aar/negu-release.aar" "$out/$aar/"
        done
        ;;
    *) exit 2 ;;
esac
export NEGU_CONSUMER_REVISION="$revision"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export CMAKE_BUILD_PARALLEL_LEVEL=1
cp -R platforms/tests/android-app/{build.gradle,settings.gradle,src} "$work/"
bin="$ANDROID_HOME/ndk/28.2.13676358/toolchains/llvm/prebuilt/linux-x86_64/bin"
for abi in arm64-v8a x86_64; do
    triple=x86_64-linux-android
    if [[ $abi == arm64-v8a ]]; then triple=aarch64-linux-android; fi
    libs="$work/src/main/jniLibs/$abi"
    mkdir -p "$libs"
    rustc --edition 2024 --crate-type=cdylib --target "$triple" -C linker="$bin/${triple}24-clang" \
        -C link-arg=-Wl,-z,max-page-size=16384,-soname,libnegu_peer.so -C opt-level=s \
        platforms/tests/android-app/peer.rs -o "$libs/libnegu_peer.so"
done
cp sdk/android/gradle.properties "$work/"
mkdir -p "$work/libs" "$work/src/main/assets"
(cd target/portable/fixtures && sha256sum -c ../../../platforms/tests/portable/SHA256SUMS)
cp target/portable/fixtures/{control,number,interop}.nbc "$work/src/main/assets/"
for variant in runtime compiler; do
    cp "$out/$variant/gradle/outputs/aar/negu-release.aar" "$work/libs/$variant.aar"
done
cd "$work"
"${GRADLE:-gradle}" --build-cache --no-daemon --max-workers=1 -PconsumerRevision="$revision" apkFromRuntime apkFromCompiler bundletoolClasspath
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
BUNDLETOOL_CP="$(cat build/bundletool.cp)" python3 "$root/platforms/android/splits.py"
