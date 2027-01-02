# Sólo el dispositivo USB seleccionado al comenzar. No tocar instalaciones previas.
out=target/portable/android
adb="$ANDROID_HOME/platform-tools/adb"
serial=$("$adb" -d get-serialno)
device() { timeout 180 "$adb" -s "$serial" "$@"; }
[[ $(device shell am get-current-user) == 0 ]]
[[ $(device shell getprop ro.product.cpu.abi) == arm64-v8a ]]
existing=$(device shell pm list packages -u dev.negu)
[[ -z $existing ]] || { echo 'Hay paquetes de Negu instalados.' >&2; exit 1; }
owned=
cleanup() {
    if [[ -n $owned ]]; then
        device uninstall "$owned" || return 1
        owned=
    fi
}
trap cleanup EXIT
install_test() {
    device install --user 0 -t "$2"
    owned=$1
    local path hash
    path=$(device shell pm path "$owned")
    [[ $path == package:/data/app/*/base.apk ]]
    hash=$(device shell sha256sum "${path#package:}" | cut -d' ' -f1)
    [[ $hash == "$(sha256sum "$2" | cut -d' ' -f1)" ]]
    sha256sum "$2" >> "$dir/manifest"
}
environment() {
    {
        date -u +%FT%TZ
        device shell dumpsys battery | grep -E 'USB powered|^  (level|temperature|Charge counter):'
        device shell dumpsys thermalservice | grep 'Thermal Status:'
        device shell dumpsys display | grep -oE 'renderFrameRate [0-9.]+' | sed -n '1p'
    } | tee -a "$dir/environment"
}
record_device() {
    echo "$dir"
    git rev-parse HEAD > "$dir/manifest"
    device shell 'getprop ro.product.model; getprop ro.soc.model; getprop ro.build.fingerprint; getprop ro.product.cpu.abi; getconf PAGE_SIZE; getprop debug.checkjni' >> "$dir/manifest"
}
