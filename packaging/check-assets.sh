#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

fail() {
    printf '%s\n' "$1" >&2
    exit 1
}

check_version() {
    local number='(0|[1-9][0-9]*)' identifier semver
    identifier="($number|[0-9]*[a-zA-Z-][0-9a-zA-Z-]*)"
    semver="^$number\.$number\.$number(-$identifier(\.$identifier)*)?$"
    IFS= read -r version < VERSION || fail 'VERSION must contain one line with a final LF.'
    [[ $version =~ $semver ]] || fail 'VERSION must contain a SemVer value with an optional prerelease.'
    # Bash skips NUL bytes and read stops at the first newline.
    printf '%s\n' "$version" | cmp -s - VERSION || fail 'Unexpected bytes in VERSION.'
}

check_workspace_version() {
    [[ -e Cargo.toml ]] || return 0
    awk -v version="$version" '
        { sub(/#.*/, ""); sub(/^[[:space:]]+/, ""); sub(/[[:space:]]+$/, "") }
        /^\[/ { in_package = ($0 == "[workspace.package]"); next }
        in_package && /^version[[:space:]]*=/ {
            sub(/^version[[:space:]]*=[[:space:]]*/, "")
            count++
            if ($0 != "\"" version "\"" && $0 != "\047" version "\047") invalid = 1
        }
        END { exit (count != 1 || invalid) }
    ' Cargo.toml || fail "The version under [workspace.package] in Cargo.toml must match VERSION ($version)."
}

check_assets() {
    local file
    local shared=(windows/raktar.ico linux/raktar-code.png linux/raktar-code.desktop)
    for file in "${shared[@]}" windows/raktar.rc windows/make-icon.ps1; do
        [[ -f packaging/$file && -s packaging/$file ]] || fail "Missing or empty file packaging/$file."
    done
    if [[ -e crates/raktar-app ]]; then
        for file in "${shared[@]}"; do
            cmp -s "packaging/$file" "crates/raktar-app/$file" ||
                fail "Could not match packaging/$file with crates/raktar-app/$file."
        done
    fi
}

check_desktop_entry() {
    awk -F= '
        BEGIN {
            required["Type"] = "Application"
            required["Version"] = "1.5"
            required["Name"] = "Raktar Code"
            required["Comment"] = "Native control plane for coding agents"
            required["Exec"] = "raktar"
            required["Icon"] = "raktar-code"
            required["Terminal"] = "false"
            required["Categories"] = "Development;IDE;"
            required["StartupWMClass"] = "raktar-code"
        }
        /^\[/ {
            in_entry = ($0 == "[Desktop Entry]")
            if (in_entry) groups++
            next
        }
        in_entry && /^[^#=]+=/ {
            key = $1
            sub(/^[[:space:]]+/, "", key)
            sub(/[[:space:]]+$/, "", key)
            if (key in entries) duplicate = 1
            entries[key] = $0
        }
        END {
            if (groups != 1 || duplicate) exit 1
            for (key in required) {
                if (entries[key] != key "=" required[key]) {
                    print "Expected " key "=" required[key] > "/dev/stderr"
                    exit 1
                }
            }
        }
    ' packaging/linux/raktar-code.desktop || fail 'Invalid [Desktop Entry] group in raktar-code.desktop.'
}

check_windows_resource() {
    local parts='RAKTAR_VERSION_MAJOR,RAKTAR_VERSION_MINOR,RAKTAR_VERSION_PATCH,RAKTAR_VERSION_BUILD'
    local required=(
        '1 ICON "raktar.ico"'
        '1 VERSIONINFO'
        "FILEVERSION $parts"
        "PRODUCTVERSION $parts"
        'VALUE "FileVersion", RAKTAR_VERSION_TEXT'
        'VALUE "OriginalFilename", "raktar.exe"'
        'VALUE "ProductName", "Raktar Code"'
        'VALUE "ProductVersion", RAKTAR_VERSION_TEXT'
    )
    local statement lines
    lines=$(sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//' packaging/windows/raktar.rc) ||
        fail 'Could not read raktar.rc.'
    for statement in "${required[@]}"; do
        grep -Fxq -- "$statement" <<< "$lines" || fail "Expected $statement in raktar.rc."
    done
}

if (( $# != 0 )) && [[ $# != 2 || $1 != --tag ]]; then
    fail 'Usage: check-assets.sh [--tag v<VERSION>]'
fi
CDPATH='' cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." || fail 'Could not find the repository root.'
check_version
check_workspace_version
if (( $# > 0 )) && [[ $2 != "v$version" ]]; then
    fail "The release tag must equal v$version."
fi
check_assets
check_desktop_entry
check_windows_resource
printf 'Packaging assets match version %s.\n' "$version"
