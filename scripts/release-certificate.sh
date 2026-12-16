#!/bin/sh
# Makes the certificate the released Musubi.app is signed with, keeps it in 1Password and gives
# it to GitHub Actions. Run it yourself, once: it asks 1Password to unlock, and shows no secret.
#
#   scripts/release-certificate.sh <1Password account> [owner/repo]
#
# macOS ties the permission to press keys to an app's signature, so every release signed with one
# certificate keeps it. It is self-signed: it does not spare anyone the warning at first opening,
# which only Apple's own does.
#
# Run again with the certificate already in 1Password, it only gives it to GitHub again.
set -eu
if [ $# -lt 1 ] || [ $# -gt 2 ]; then
  echo "usage: scripts/release-certificate.sh <1Password account> [owner/repo]" >&2
  exit 2
fi
account=$1 repo=${2:-BrielOtero/musubi}
title="Musubi release signing"
name="Musubi Releases"
for tool in op gh; do
  command -v "$tool" >/dev/null || { echo "needs $tool" >&2; exit 1; }
done

umask 077
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT INT TERM
cd "$work"

# Told apart from a 1Password that did not unlock, which would make a second certificate.
op item list --account "$account" --format json > items.json
if grep -q "\"title\": *\"$title\"" items.json; then
  echo "Found \"$title\" in 1Password ($account); using it."
else
  cat > certificate.cnf <<EOF
[req]
distinguished_name = name
x509_extensions = uses
prompt = no
[name]
CN = $name
[uses]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
EOF
  # macOS's own openssl: the keychain cannot read what newer ones write.
  /usr/bin/openssl rand -hex 32 | tr -d '\n' > password
  /usr/bin/openssl req -x509 -newkey rsa:3072 -nodes -days 7300 -config certificate.cnf \
    -keyout key.pem -out certificate.pem 2>/dev/null
  /usr/bin/openssl pkcs12 -export -inkey key.pem -in certificate.pem -name "$name" \
    -out certificate.p12 -passout file:password
  base64 < certificate.p12 | tr -d '\n' > certificate.txt
  cat > item.json <<EOF
{
  "title": "$title",
  "category": "SECURE_NOTE",
  "fields": [
    { "id": "notesPlain", "type": "STRING", "purpose": "NOTES", "label": "notesPlain",
      "value": "Signs the releases of $repo (scripts/release-certificate.sh). The certificate is a PKCS #12 file in base64." },
    { "id": "certificate", "type": "CONCEALED", "label": "certificate", "value": "$(cat certificate.txt)" },
    { "id": "password", "type": "CONCEALED", "label": "password", "value": "$(cat password)" }
  ]
}
EOF
  op item create --account "$account" --template item.json >/dev/null
  echo "Made the certificate \"$name\" and kept it in 1Password ($account) as \"$title\"."
fi

# Read back from 1Password, so what GitHub signs with is what is kept.
for field in certificate password; do
  op item get "$title" --account "$account" --fields "label=$field" --reveal | tr -d '"\n' > "$field.kept"
  [ -s "$field.kept" ] || { echo "1Password gave no $field" >&2; exit 1; }
done
base64 -D < certificate.kept > kept.p12
/usr/bin/openssl pkcs12 -in kept.p12 -passin file:password.kept -nokeys -clcerts 2>/dev/null |
  /usr/bin/openssl x509 -noout -subject -enddate

gh secret set MACOS_CERTIFICATE --repo "$repo" < certificate.kept
gh secret set MACOS_CERTIFICATE_PASSWORD --repo "$repo" < password.kept
echo "Given to GitHub Actions in $repo. The next build is signed with it."
