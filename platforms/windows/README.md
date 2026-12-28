# Windows packaging

No Windows build ships or is tested yet; this script is the manual path. It uses Inno Setup 7. In a Visual Studio x64 Developer PowerShell:

```powershell
# An unsigned installer for local testing; nothing is uploaded or published
.\platforms\windows\package-windows.ps1 -Iscc 'C:\path\to\ISCC.exe'

# Once the certificate is issued and connected through a hardware token or a cloud signing client,
# pick the current user's certificate by thumbprint
.\platforms\windows\package-windows.ps1 -Iscc 'C:\path\to\ISCC.exe' `
  -CertificateThumbprint '<40-character certificate thumbprint>' `
  -TimestampUrl 'http://time.certum.pl'
```

The installer carries the sync server for Set up with Cloudflare. Build it on macOS or Linux with `scripts/sync-worker-build.sh`, copy `crates/delu-sync-server/build` to the Windows machine and set `$env:DELU_SYNC_SERVER_DIR` to that folder. The script stops without it, or when a file does not match the folder's `SHA256SUMS`.

Signing uses `signtool.exe` from the Windows SDK; `-SignTool` sets its path. The timestamp URL should be the certificate authority's RFC 3161 service (Certum in the example). The script signs the app, the installer and the uninstaller separately, checks the publisher, the trusted signature and the timestamp, and stops on any failure. The final installer and its SHA-256 go to `dist/windows/signed/` or `dist/windows/unsigned/`; the intermediate directories are not for release.

The installer lets you choose the location and an optional desktop shortcut, and by default installs for the current user only. Uninstalling keeps your documents. On Windows, documents live in `Delupad` inside the system Documents folder.

On every platform, never commit credentials, private keys or certificate files.
