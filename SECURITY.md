# Security policy

## Reporting a vulnerability

Please report security problems privately, so a fix can ship before the details are public. Use GitHub's private
vulnerability reporting: open this repository's **Security** tab and choose **Report a vulnerability**. Please do not
open a public issue or pull request for it.

Say what you found, how to reproduce it, and which build (version, platform) you used. We aim to answer within a week.

## What matters most here

Delupad never changes the text of a note, damages a note's file or deletes it unless the person does (CONSTITUTION.md,
Article 7), keeps keys in the operating system's keychain, and sends nothing off the device unless a feature is turned
on (docs/architecture/network.md). A report that shows any of these broken is the kind we most want to hear about:

- a way for the app, a synced device or a malformed note to change, corrupt or delete a note unasked;
- a key, token or note text reaching a place it should not (a log, a crash report, a URL, a request to the wrong host);
- a flaw in Delu Sync's encryption or pairing (docs/spec/sync-protocol.md has the protocol), or in the self-hostable server;
- a way to run code through a note, a link, an image or a pasted file.

## Supported versions

Fixes go to the latest release and to `main`.
