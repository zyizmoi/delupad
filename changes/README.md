# Release notes

[CHANGELOG.md](../CHANGELOG.md) is written for a person who writes in Delupad. GitHub and the app show the same section. This folder holds what is not in a release yet, one small file for each change.

## A change file

Write `changes/<branch>.md` in the same commit as the change. The name is the branch without its prefix; a second entry from one branch is `<branch>-2.md`. A change that a person with the last release would not notice gets no file. A fix to something that no release has had edits that thing's file.

The file is a category line, a blank line, and the entry on one line:

```text
Fixed 0.2.0-beta.5

**A half-typed title no longer renames your file.** The file gets its new name once, when you finish the title.
```

The category is one of:

- `New`, `Improved`, `Technical`
- `Fixed <version>`, with the released version that had the fault. It has a section in CHANGELOG.md.
- `Android`: a change that only the Android app has. The entry is one or two plain sentences with no bold. At a release it joins an entry in one of the groups, or the closing line.

## What goes in

- A change that a person with the last release would notice.
- Out: a fault that no released version had, tests, tools, and sync while it is off.
- `Technical` is for speed, memory, battery, app size and security.
- A bold sentence says what changed for you. One or two more say what to do or what happened before.
- Plain words: no names of functions, no pixel sizes, no selling words.
- A link is a full `https://` address and stands last in its entry, as a sentence of its own.

## A section of CHANGELOG.md

The app reads this form, so keep to it exactly.

```text
## <version> - <date>

One summary paragraph.

### New

- **Bold sentence.** One or two more.
![What the picture shows](https://example.com/picture.png)

### Improved

- **Bold sentence.** One or two more.

### Fixed

- **Bold sentence.** One or two more.

### Technical

- **Bold sentence.** One or two more.

Android is experimental. One line on where to get it and how to install it.
```

- `<version>` is `X.Y.Z` or `X.Y.Z-beta.N`, and `<date>` is `YYYY-MM-DD`. A section ends at the next `## ` line. The text above the first one is the file's header. The newest section is first.
- Every paragraph and every entry is one line. Blank lines carry no meaning.
- The summary paragraph is required and is at most 300 characters. A small release is this sentence and its entries. With one fix, the sentence is enough.
- The groups are `New`, `Improved`, `Fixed` and `Technical`, each at most once, in this order. An empty group is left out.
- An entry starts with `- **`. The bold sentence ends with a full stop, a question mark or an exclamation mark. An entry is at most 200 characters. At most 25 entries in a section, and at most 4 under Technical.
- A line that starts with `![` is a picture, under a `New` entry that is easier to see than to read. At most one in a section. It is for GitHub; the app skips it.
- The Android line is optional. It is a plain paragraph after the last group, starts with `Android`, and is at most 300 characters.
- Inside a line, only `**bold**` and `[text](https://address)` are Markdown, so write no backticks. Every other character is itself.
- An entry for some systems only ends in a comment that names them, which GitHub does not show: `<!-- only: mac linux -->`. The names are `mac`, `linux`, `windows`, `android` and `web`. The app leaves the entry out everywhere else, in the card and in the list. A change file writes the same comment, and the release keeps it. The summary and the Android line have none: they are true on every system.
- A line has at most one link, at its end after a full sentence. The app shows it as a button under the text.
- Lengths count what a reader sees: not the `**` marks, and not the address of a link.

## At a release

One agent runs the prompt below. The maintainer checks the facts and reads the result.

> Read every file in changes/ and the last section of CHANGELOG.md. Write the section for this version for a person who writes in Delupad and has never seen its code. Join files that give the reader the same news. Leave out what fails the rules in changes/README.md. Order each category by how many writers meet the change. Add no fact that is not in a file. Delete the files, and list each one in the commit message as used or left out, with the reason.

The new section and the deleted files are one commit. Its message has one line for each file:

```text
used: share-link.md
left out: toggles.md (few writers meet it)
```

Over 25 entries, the ones that fewest writers meet go. When `0.2.0` ships, its section is written from the beta sections of CHANGELOG.md, joined as if the betas did not exist.

## The check

`cargo xtask guard changes` reads every file here and the newest section of CHANGELOG.md. In the release commit it also proves that every file was listed and deleted. It does not ask for a file: a branch without one passes.

## Words the check refuses

A word that starts with one of these is refused, in any case. Keep the list short.

```text
seamless
effortless
powerful
blazing
delightful
magical
revolutionary
supercharge
refactor
crate
wasm
gpui
```
