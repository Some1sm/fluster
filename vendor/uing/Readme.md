# uing, with changes for Fluster

This is [uing](https://git.speykious.dev/Speykious/uing) by Speykious, at commit `772b859`. The license is in
[LICENSE](LICENSE). The examples and what belongs to them are left out.

What is different:

- What is typed into text inputs has the size that the scale factor asks for, and the cursor, the selection and the
  mouse fit to it. Before, it always had the size for a scale of 100 %.
- The edges of widgets are at whole pixels of the screen, also when the scale factor isn't a whole number.
- Selecting text works with every scale factor. Before, it selected and marked the wrong part.
- Images that have their real size are drawn exactly on the pixels of the screen.
- `UiContext::copy_to_clipboard` copies any text, not only what is selected.
- `TextProps::spans` gives parts of a text another style: bold, italic, underlined, crossed out,
  monospaced, or in another color.
- Text inputs have actions for going to the start and the end of the line or of the text, and
  `UiContext::select_input_text` selects a part of one.
- A click on a text that is gone right after it, like the one of a button that closes a dialog, doesn't select anything.
- What gets the focus because of a click keeps it. Before, letting go of the mouse button took it away again.
- The lists of what can have the focus and of selectable texts always end. Before, they could go in circles when things
  on the screen changed their order, and the program stopped answering until it had used up the memory.
- Rows that go on in the next line are as high as all of their lines. Before, whatever came below was drawn over them.
- Images can have round corners. Before, their corners were always sharp.
