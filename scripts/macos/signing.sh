#!/bin/sh
# The pinned signing identity of sumie.app, in one place for bundle.sh, keychain.sh, the release
# workflow and the macos-signing gate.
#
#   scripts/macos/signing.sh pin            the SHA-1 of the certificate's DER form, upper-case hex
#   scripts/macos/signing.sh requirement    the designated requirement that pins it
#   scripts/macos/signing.sh verify APP     fails unless APP's signature satisfies that requirement
#                                           and APP's designated requirement is exactly it
#
# The certificate is packaging/macos/signing.pem; SUMIE_SIGN_PEM names another (the gate signs
# with a disposable one). codesign picks the identity by this hash, and the requirement names
# the leaf by it, so every build signed with the key satisfies the same requirement.
set -eu

root=$(CDPATH='' cd "$(dirname "$0")/../.." && pwd -P)
pem=${SUMIE_SIGN_PEM:-$root/packaging/macos/signing.pem}
[ -s "$pem" ] || { echo "signing: missing or empty certificate: $pem" >&2; exit 2; }
hash=$(openssl x509 -in "$pem" -outform DER | openssl dgst -sha1 -r | cut -d' ' -f1)
pin=$(printf '%s' "$hash" | tr a-f A-F)
# codesign -d prints a requirement's hashes in lower case; verify compares that text.
req="identifier \"io.github.zakkaus.sumie\" and certificate leaf = H\"$hash\""

case ${1-}:$# in
    pin:1) printf '%s\n' "$pin" ;;
    requirement:1) printf '%s\n' "$req" ;;
    verify:2)
        codesign --verify --deep --strict -R "=$req" "$2"
        # -R alone also passes an app signed by the right key under a weaker requirement, such
        # as the identifier alone, which a later build signed with another key would satisfy.
        designated=$(codesign -d -r- "$2" 2>&1 | sed -n '/^designated => /p')
        [ "$designated" = "designated => $req" ] || {
            printf 'signing: %s has the designated requirement "%s", not "%s"\n' "$2" "$designated" "$req" >&2
            exit 1
        }
        ;;
    *)
        printf 'usage: %s pin | requirement | verify APP\n' "$0" >&2
        exit 2
        ;;
esac
