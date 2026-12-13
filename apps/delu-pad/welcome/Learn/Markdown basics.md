Everything you write is Markdown, saved as a `.md` file. Type the marks yourself, or press `/` and pick a block.

## Headings and text

Start a line with `#`, `##` or `###` for headings. Wrap words in `**two stars**` for **bold**, `*one star*` for *italic* and `==two equals==` for a highlight.

## Lists and tasks

- A bullet starts with `-`
- Another one

1. A numbered list starts with `1.`
2. It counts for you

- [ ] A task starts with `- [ ]`
- [x] Click the box to tick it

## Quotes and callouts

> A quote starts with `>`.

> [!NOTE]
> A callout adds a label: `> [!NOTE]`.

## Code

Use backticks for `inline code`, or three of them for a block:

```rust
fn main() {
    println!("hello");
}
```

## Tables

| Block | Mark |
|---|---|
| Heading | `#` |
| Task | `- [ ]` |
| Quote | `>` |

## Links and tags

To link to another note, type `@` (or `[[`) and pick its title, like [[Welcome to Delupad]]. The other note lists your link under Linked here. Press `Cmd+K` (`Ctrl+K`) to find any note.

Add tags at the top of a note, in a short block between two lines of `---`:

```
---
tags: [ideas, draft]
---
```
