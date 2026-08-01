# Sample diagrams

One `.mmd` file per supported diagram type, for eyeballing rendered output in
the terminal.

```bash
# Render everything
just samples

# Render one (matches by name fragment)
just sample gantt

# Or directly, without just
figurehead --log-level warn convert -i samples/04_state.mmd

# Try a different character set: ascii | unicode | unicode-math | compact
just samples ascii
```

`--log-level warn` suppresses the pipeline INFO logs that otherwise print to
stderr.
