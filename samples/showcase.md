---
title: Front matter is hidden, as on GitHub
---

# GFM Viewer showcase

This file exercises the GitHub Flavored Markdown features that GFM Viewer renders. Open it with
`gfmviewer samples\showcase.md` and edit it in another program to watch the view refresh.

## Text formatting

**Bold**, *italic*, ***both***, ~~strikethrough~~, `inline code`, <kbd>Ctrl</kbd>+<kbd>C</kbd>,
<sub>subscript</sub> and <sup>superscript</sup>. Emoji shortcodes work too :tada: :rocket: :+1:.

Autolinks: https://github.com and www.example.com, plus a [regular link](https://docs.github.com "GitHub Docs").
A link to a [section below](#tables) and to [another file](other.md#second-section).

## Lists

1. First item
2. Second item
   - Nested bullet
   - Another one
     1. Deeply nested
3. Third item

### Task lists

- [x] Render GFM with comrak
- [x] Watch the file for changes
- [ ] Take over the world

## Tables

| Left aligned | Centered | Right aligned |
| :----------- | :------: | ------------: |
| `git status` | List all *new or modified* files | 1 |
| `git diff` | Show file differences that **haven't been** staged | 22 |
| ~~old~~ | :sparkles: | 333 |

## Code

```rust
use std::collections::HashMap;

/// Count words in a string.
fn word_count(text: &str) -> HashMap<&str, usize> {
    let mut counts = HashMap::new();
    for word in text.split_whitespace() {
        *counts.entry(word).or_insert(0) += 1;
    }
    counts
}
```

```python
def fib(n: int) -> int:
    """Return the nth Fibonacci number."""
    return n if n < 2 else fib(n - 1) + fib(n - 2)
```

```diff
- removed line
+ added line
```

    Indented code block without highlighting.

## Alerts

> [!NOTE]
> Useful information that users should know, even when skimming content.

> [!TIP]
> Helpful advice for doing things better or more easily.

> [!IMPORTANT]
> Key information users need to know to achieve their goal.

> [!WARNING]
> Urgent info that needs immediate user attention to avoid problems.

> [!CAUTION]
> Advises about risks or negative outcomes of certain actions.

> A plain block quote.
>
> > Nested quote.

## Math

Inline math: $E = mc^2$ and $`\sqrt{x^2 + y^2}`$.

$$
\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}
$$

```math
\begin{bmatrix} a & b \\ c & d \end{bmatrix}^{-1} = \frac{1}{ad - bc}\begin{bmatrix} d & -b \\ -c & a \end{bmatrix}
```

## Mermaid

```mermaid
flowchart LR
    A[Markdown file] -->|comrak| B(HTML)
    B --> C{WebView2}
    C -->|light| D[GitHub light theme]
    C -->|dark| E[GitHub dark theme]
```

```mermaid
sequenceDiagram
    Editor->>File: Save
    File-->>Viewer: Change notification
    Viewer->>Viewer: Re-render, keep scroll position
```

## Footnotes

Here is a simple footnote[^1]. With some additional text after it.

[^1]: My reference.

## HTML

<details>
<summary>Click to expand</summary>

Hidden content with **markdown** inside.

</details>

<p align="center">
  <img src="logo.svg" width="96" alt="Logo">
</p>

<script>document.body.innerHTML = "scripts must not run";</script>

---

## Headings for the table of contents

### Third level
#### Fourth level
##### Fifth level
###### Sixth level

## The end

Last line.
