# uing, with changes for Fluster

This is [uing](https://git.speykious.dev/Speykious/uing) by Speykious, at commit `772b859`. The license is in
[LICENSE](LICENSE). The examples and what belongs to them are left out.

What is different:

- What is typed into text inputs has the size that the scale factor asks for, and the cursor, the selection and the
  mouse fit to it. Before, it always had the size for a scale of 100 %.
- Images that have their real size are drawn exactly on the pixels of the screen.
- `UiContext::copy_to_clipboard` copies any text, not only what is selected.
