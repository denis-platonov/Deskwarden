#!/bin/bash
# Gets a GitHub Mac ready to sign a release with our Developer ID, and says so
# to the steps after it through GITHUB_ENV, where bundle.sh looks. With none of
# the secrets set it does nothing, and the app is signed ad hoc as before.
# docs/mac-signing.md says where each secret comes from.
#
#   MAC_CERTIFICATE            the Developer ID Application certificate and its key, a .p12, in base64
#   MAC_CERTIFICATE_PASSWORD   the password that .p12 was saved with
#   MAC_NOTARY_KEY             the App Store Connect API key, the .p8 file's text
#   MAC_NOTARY_KEY_ID          that key's ID
#   MAC_NOTARY_ISSUER          the issuer ID shown above the list of keys
set -euo pipefail

names=(MAC_CERTIFICATE MAC_CERTIFICATE_PASSWORD MAC_NOTARY_KEY MAC_NOTARY_KEY_ID MAC_NOTARY_ISSUER)
missing=()
for name in "${names[@]}"; do
  [ -n "${!name:-}" ] || missing+=("$name")
done
if [ ${#missing[@]} = ${#names[@]} ]; then
  echo "::notice::no Developer ID here, so the Mac app is signed ad hoc"
  exit 0
fi
if [ ${#missing[@]} != 0 ]; then
  echo "::error::to sign the Mac app these secrets are missing too: ${missing[*]}"
  exit 1
fi

umask 077
folder=$(mktemp -d "$RUNNER_TEMP/signing.XXXXXX")
keychain=$folder/signing.keychain-db
lock=$(openssl rand -hex 24)
trap 'rm -f "$folder/certificate.p12"' EXIT
printf %s "$MAC_CERTIFICATE" | base64 --decode > "$folder/certificate.p12"
printf '%s\n' "$MAC_NOTARY_KEY" > "$folder/notary.p8"

security create-keychain -p "$lock" "$keychain"
security set-keychain-settings -lut 7200 "$keychain"
security unlock-keychain -p "$lock" "$keychain"
security import "$folder/certificate.p12" -k "$keychain" -P "$MAC_CERTIFICATE_PASSWORD" -T /usr/bin/codesign > /dev/null
# Lets codesign use the key with nobody there to say yes.
security set-key-partition-list -S apple-tool:,apple: -s -k "$lock" "$keychain" > /dev/null
security list-keychains -d user -s "$keychain" login.keychain-db

identity=$(security find-identity -v -p codesigning "$keychain" | sed -n 's/.*) \([0-9A-F]\{40\}\) "Developer ID Application: .*/\1/p' | head -1)
if [ -z "$identity" ]; then
  echo "::error::MAC_CERTIFICATE holds no valid Developer ID Application certificate with its key"
  exit 1
fi
{
  echo "MAC_SIGN_IDENTITY=$identity"
  echo "MAC_NOTARY_KEY_FILE=$folder/notary.p8"
  echo "MAC_NOTARY_KEY_ID=$MAC_NOTARY_KEY_ID"
  echo "MAC_NOTARY_ISSUER=$MAC_NOTARY_ISSUER"
} >> "$GITHUB_ENV"
echo "ready to sign with our Developer ID"
