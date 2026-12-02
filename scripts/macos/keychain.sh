#!/bin/sh
# A throwaway keychain that holds sumie's signing identity for scripts/macos/bundle.sh.
#
#   scripts/macos/keychain.sh create KEYCHAIN P12
#   scripts/macos/keychain.sh delete KEYCHAIN
#
# KEYCHAIN is a path ending in .keychain-db, which `security create-keychain` keeps as given.
# create imports P12 with the password in SUMIE_SIGN_P12_PASSWORD, lets codesign use the key
# without a prompt, puts the keychain on the user search list (saving the old list beside it)
# and checks that it holds the identity scripts/macos/signing.sh pins. It removes P12 whether
# or not the import succeeds. delete undoes whatever create got to.
#
# Both passwords pass through `security`'s argv: the release runs on a single-tenant hosted VM.
# Never run this with xtrace.
set -eu

macos=$(CDPATH='' cd "$(dirname "$0")" && pwd -P)
case ${1-}:$# in
    create:3)
        keychain=$2
        p12=$3
        trap 'rm -f "$p12"' EXIT
        pin=$("$macos/signing.sh" pin)
        password=$(openssl rand -hex 24)
        security create-keychain -p "$password" "$keychain"
        security set-keychain-settings -lut 3600 "$keychain"
        security unlock-keychain -p "$password" "$keychain"
        security import "$p12" -k "$keychain" -f pkcs12 -P "$SUMIE_SIGN_P12_PASSWORD" -T /usr/bin/codesign
        rm -f "$p12"
        security set-key-partition-list -S apple-tool:,apple: -s -k "$password" "$keychain" >/dev/null
        security list-keychains -d user > "$keychain.search"
        xargs security list-keychains -d user -s "$keychain" < "$keychain.search"
        security find-identity -p codesigning "$keychain" | grep -q "$pin" || {
            echo "keychain: $keychain does not hold the identity $pin" >&2
            exit 1
        }
        ;;
    delete:2)
        keychain=$2
        # The keychain holds the private key, so a failed restore must not keep it.
        status=0
        if [ -f "$keychain.search" ]; then
            xargs security list-keychains -d user -s < "$keychain.search" || status=$?
            rm -f "$keychain.search"
        fi
        if [ -e "$keychain" ]; then
            security delete-keychain "$keychain" || status=$?
        fi
        exit "$status"
        ;;
    *)
        printf 'usage: %s create KEYCHAIN P12 | delete KEYCHAIN\n' "$0" >&2
        exit 2
        ;;
esac
