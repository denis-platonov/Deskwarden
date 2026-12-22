# Signing the Mac app

Until this is done, macOS warns when Deskwarden is first opened, and forgets
that it may type into other apps with each new version. Releases sign
themselves as soon as the five secrets below exist. Nothing else has to change.

You need a paid [Apple Developer Program](https://developer.apple.com/programs/)
membership, and a Mac for steps 1 and 2.

1. **Make the certificate.** In Xcode: Settings > Accounts > your team >
   Manage Certificates > **+** > **Developer ID Application**. Only the
   account's owner can make this kind.
2. **Save it with its key.** In Keychain Access, under My Certificates,
   right-click "Developer ID Application: ..." > Export, as a `.p12`, with a
   password. Then, in Terminal, copy it as text:

   ```sh
   base64 -i certificate.p12 | pbcopy
   ```

3. **Make the key for notarizing.** In
   [App Store Connect](https://appstoreconnect.apple.com/access/integrations/api):
   Users and Access > Integrations > Team Keys > **+**, with the Developer
   role. The `.p8` file can be downloaded once.
4. **Give them to GitHub.** In the Deskwarden repository: Settings > Secrets
   and variables > Actions > New repository secret.

   | Secret | What goes in it |
   |---|---|
   | `MAC_CERTIFICATE` | the text copied in step 2 |
   | `MAC_CERTIFICATE_PASSWORD` | the password from step 2 |
   | `MAC_NOTARY_KEY` | everything in the `.p8` file |
   | `MAC_NOTARY_KEY_ID` | the key's ID, from the list in App Store Connect |
   | `MAC_NOTARY_ISSUER` | the issuer ID, above that list |

Keep the `.p12`, its password and the `.p8` somewhere safe, such as your vault,
and delete the copies on the Mac. Never put them in the repository or a chat.

The next release is then signed and notarized. With only some of the five set
it stops and names the ones that are missing. The first signed version asks once more
to be allowed under Privacy & Security > Accessibility; later ones keep it.

The Windows app is another matter: see [code-signing-policy.md](code-signing-policy.md).
