# frienderer, with changes for Fluster

This is [frienderer](https://git.speykious.dev/Speykious/frienderer) 0.15.0 by Speykious, as it is on crates.io. The
license is in [LICENSE](LICENSE). The examples are left out.

What is different:

- Parts of a text can have another color than the rest (`TextBrush`).
- Texts and clipped areas begin at whole pixels of the screen, also when the scale factor isn't a whole number.
  Before, they were blurry then.
