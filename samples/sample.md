# Sample document

This file exercises the renderer: **bold**, *italic*, ~~strike~~, `inline code`, and a [link to the other note](other.md).
External link: [egui](https://github.com/emilk/egui). Jump to [the table](#a-table).

## Task list

- [x] Render markdown
- [ ] Edit with Cmd+E
- Nested list
  - child item

## A table

| Feature | Shortcut | Notes |
|--------:|:--------:|-------|
| Sidebar | Cmd+B    | toggles explorer |
| Edit    | Cmd+E    | raw text |

## Code

```rust
fn main() {
    let greeting = "hello";
    println!("{greeting}, world");
}
```

> A blockquote with *emphasis*.

> [!NOTE]
> GitHub-style alert.

## Local image

![swatch](swatch.png)

---

Footnote reference[^1].

[^1]: The footnote.
