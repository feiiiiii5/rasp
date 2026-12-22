# Divergences

Places where `rasp fmt` deliberately prints something other than the formatter it otherwise matches, because matching it would change what the code does or renders.

## Swift: the line after a shebang stays on its own line

swift-format 6.4.4 moves a comment that follows a `#!` line onto the `#!` line, and another one on every further run. The script then no longer starts, because the comment becomes part of the interpreter's name or arguments. It also misses a `// swift-format-ignore-file` there. rasp formats the code below the shebang on its own and puts the shebang back as written, with one blank line after it where the source had any.

With the source:

```text
#!/usr/bin/env swift
// Prints a greeting.
print( "hi" )
```

swift-format prints:

```text
#!/usr/bin/env swift  // Prints a greeting.
print("hi")
```

rasp prints:

```text
#!/usr/bin/env swift
// Prints a greeting.
print("hi")
```

## Astro: text inside a component keeps its edge whitespace

prettier-plugin-astro 1.1.2 lays out a component's direct text like element text: it drops whitespace at the edges and joins lines. Astro passes that text to the component's slot as written, so the plugin's layout changes the rendered page. rasp keeps a line break wherever the source has whitespace at an edge, and keeps text glued to a tag glued.

With a component `I` that renders `<em><slot /></em>`, and the source:

```text
<p>Read the<I>
  docs
</I>today.</p>
```

which renders `<p>Read the<em>\n  docs\n</em>today.</p>` and reads "Read the docs today.":

prettier-plugin-astro prints the following, which renders `<p>Read the<em>docs</em>today.</p>` and reads "Read thedocstoday.":

```text
<p>
  Read the<I>docs</I>today.
</p>
```

rasp prints the following, which renders `<p>Read the<em>\n    docs\n  </em>today.</p>` and still reads "Read the docs today.":

```text
<p>
  Read the
  <I>
    docs
  </I>
  today.
</p>
```

Checked with `astro build` on Astro 7.4.14.

## Markdown: a code span line that would open a block stays indented

Prettier 3.10.3 prints the later lines of a code span without the indentation of the list or quote around it, so each run moves such a line further to the left. Once it is far enough left, a line that starts like a list item, a heading or another block is no longer part of the code span. rasp keeps the indentation of those lines and moves the others where repeated runs of Prettier put them.

With the source:

```text
- a `b(
      - c)` d
```

which renders one item, Prettier prints the following on its second run, which renders a list inside the item:

```text
- a `b(
  - c)` d
```

rasp prints the source as it is.

## `.inc`, `.scd`, `.yy` and `.ice` files are left alone

Prettier 3.10.3 picks a parser from the file extension and reads `.inc` as HTML, `.scd` as Markdown, and `.yy` and `.ice` as JSON. In most projects these extensions belong to other languages: `.inc` is a C, assembly, BitBake or PHP include, `.scd` a scdoc manual page, `.yy` a Bison grammar and `.ice` a Slice interface.

Prettier turns this C include:

```text
// Opcodes.
#ifndef OP
#define OP(name)
#endif
OP(ADD)
```

into this, where the first comment has swallowed `#ifndef OP`:

```text
// Opcodes. #ifndef OP #define OP(name) #endif OP(ADD)
```

rasp formats none of these files.
