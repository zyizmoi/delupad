#!/usr/bin/env python3
"""Copies notes the Flatpak sandbox holds into the Documents folder, where their writer looks.

It only copies: nothing is moved, changed, written over or deleted. What it makes appears
whole or not at all; the only things it removes are its own temporary files.

1. Bundles built before 17 Dec 2026 had no Documents permission, so a note in the default
   place lived in memory and was gone at quit. The app's parsed-note cache still holds each
   note's title and plain text, and its next save would write over that, so the first start
   copies the cache aside and writes out as text files the notes that are not on disk.
2. On a desktop with no Documents folder the grants can reach, --persist=Documents keeps
   notes in ~/.var/app/app.delu.pad/Documents. Once a real Documents folder appears it is
   mounted in front of that one, so the kept notes are copied into it.
"""

import fcntl
import html
import json
import os
import re
import shutil
import sys
import time

# How long a second start waits for the first one's copy before it starts the app without copying.
WAIT_SECONDS = 3


def documents(home, config):
    """The app's own rule: XDG_DOCUMENTS_DIR, else ~/Documents."""
    try:
        with open(os.path.join(config, "user-dirs.dirs"), encoding="utf-8") as dirs:
            for line in dirs:
                key, _, value = line.strip().partition("=")
                if key == "XDG_DOCUMENTS_DIR":
                    value = value.strip('"').replace("$HOME", home, 1)
                    if os.path.isabs(value) and os.path.normpath(value) != home:
                        return value
    except OSError:
        pass
    return os.path.join(home, "Documents")


def lock(data):
    """One start at a time copies. Returns the held lock, or None after a short wait."""
    folder = os.path.join(data, "delu-pad")
    os.makedirs(folder, exist_ok=True)
    held = open(os.path.join(folder, "flatpak-copy.lock"), "w")
    give_up = time.monotonic() + WAIT_SECONDS
    while True:
        try:
            fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
            return held
        except BlockingIOError:
            if time.monotonic() >= give_up:
                held.close()
                return None
            time.sleep(0.05)


def copy_tree_whole(source, target):
    """`target` appears complete or not at all, and a failed copy leaves nothing behind."""
    part = os.path.join(os.path.dirname(target), ".delu-pad-copying")
    shutil.rmtree(part, ignore_errors=True)  # only ever our own, and we hold the lock
    try:
        shutil.copytree(source, part, symlinks=True)
        os.rename(part, target)
    finally:
        shutil.rmtree(part, ignore_errors=True)


def publish(temp, path):
    """Gives the finished `temp` the name `path`, never over a file already there."""
    try:
        os.link(temp, path)
    except FileExistsError:
        raise
    except OSError:  # no hard links here (a FAT card, some network folders)
        if os.path.lexists(path):
            raise FileExistsError(path) from None
        os.rename(temp, path)


def remove(path):
    try:
        os.remove(path)
    except FileNotFoundError:
        pass


def write_new(folder, name, text):
    """Writes `text` to a free file name, whole or not at all; the same text there is left as it is."""
    temp = os.path.join(folder, ".delu-pad-writing")
    # Removed, never opened: after a stopped start it can share its text with a finished note.
    remove(temp)
    try:
        with open(temp, "x", encoding="utf-8") as out:
            out.write(text)
        number = 1
        while True:
            path = os.path.join(folder, f"{name}.md" if number == 1 else f"{name} {number}.md")
            try:
                publish(temp, path)
                return
            except FileExistsError:
                with open(path, encoding="utf-8", errors="replace") as there:
                    if there.read() == text:
                        return
                number += 1
    finally:
        remove(temp)


def holds(path, text):
    """Whether the file at `path` has every word of `text`, in order: the note is on disk."""
    try:
        with open(path, encoding="utf-8", errors="replace") as file:
            there = file.read()
    except OSError:
        return False
    if path.endswith(".xml"):  # the app's own format: compare its text, not its markup
        there = html.unescape(re.sub(r"<[^>]*>", "", there))
    at = 0
    for word in text.split():
        at = there.find(word, at)
        if at < 0:
            return False
        at += len(word)
    return True


def recover_cached_notes(home, cache, data, docs):
    marker = os.path.join(data, "delu-pad", "earlier-flatpak-kept")
    if os.path.exists(marker):
        return
    lists = os.path.join(cache, "delu-pad", "list")
    aside = os.path.join(data, "delu-pad", "earlier-flatpak-cache")
    os.makedirs(os.path.dirname(marker), exist_ok=True)
    if os.path.isdir(lists) and not os.path.isdir(aside):
        copy_tree_whole(lists, aside)
    if os.path.isdir(aside):
        # Those bundles saw no real folder, so a note they lost was under ~/Documents.
        lost = os.path.join(home, "Documents", "")
        out = os.path.join(docs, "Delupad", "Recovered from an earlier Flatpak")
        for file in sorted(os.listdir(aside)):
            try:
                with open(os.path.join(aside, file), encoding="utf-8") as cached:
                    notes = list(json.load(cached)["docs"].items())
            except (OSError, ValueError, KeyError, AttributeError):
                print(f"delu-pad: unreadable cache kept at {aside}/{file}", file=sys.stderr)
                continue
            for path, note in notes:
                if not path.startswith(lost) or holds(path, note.get("body", "")):
                    continue
                title = note.get("title") or os.path.splitext(os.path.basename(path))[0]
                name = title.replace("/", "-").replace("\0", "").strip(". ")[:60] or "Untitled"
                os.makedirs(out, exist_ok=True)
                write_new(out, name, f"{title}\n\n{note.get('body', '')}\n")
    mark(marker)


def mark(marker):
    """Records that a copy is done; delu-pad-start.sh tests the same files."""
    with open(marker, "w", encoding="utf-8"):
        pass


def copy_persisted_notes(home, app, data, docs):
    """Copies them once: a copy the person deletes, renames or moves is not made again."""
    marker = os.path.join(data, "delu-pad", "kept-inside-flatpak-copied")
    kept = os.path.join(home, ".var", "app", app, "Documents", "Delupad")
    real = os.path.join(docs, "Delupad")
    out = os.path.join(real, "Kept inside Flatpak")
    if os.path.exists(marker) or not os.path.isdir(kept):
        return
    # With no real folder mounted over it, the app's Documents is the kept one.
    if os.path.isdir(real) and os.path.samefile(kept, real):
        return
    # A folder already there is an earlier start's, stopped before it could mark it.
    if not os.path.lexists(out):
        os.makedirs(real, exist_ok=True)
        copy_tree_whole(kept, out)
    mark(marker)


def main():
    home = os.path.normpath(os.environ["HOME"])
    data = os.environ["XDG_DATA_HOME"]
    docs = documents(home, os.environ["XDG_CONFIG_HOME"])
    held = lock(data)
    if held is None:
        print("delu-pad: another start is still copying the sandbox's notes", file=sys.stderr)
        return
    with held:
        recover_cached_notes(home, os.environ["XDG_CACHE_HOME"], data, docs)
        copy_persisted_notes(home, os.environ["FLATPAK_ID"], data, docs)


if __name__ == "__main__":
    main()
