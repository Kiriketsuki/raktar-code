# Proof stamp

One block prints a stack of matching sheets. A brass key holds the type in place. The K reads backward on the die and forward on the top sheet.

## Drawing

Use a 128-unit square for the master. Draw contours at 1.8 to 2.2 units and grain lines at about 1 unit. Light falls from the upper left. Use plum `#472e32` for outlines, cherry `#973f39` for the handle, brass `#c19a57` for the key and cream `#fff0cc` for fresh paper.

Use the hand-drawn pixel versions at 16 and 32 px. Their silhouettes span 14 and 27 pixels respectively. At 16 px, a clear row separates the die from the print. At 32 px, the collar and the paper edges return.

The [studies](explorations/) include the early letterforms, Register as study 4, a proof stamp, a seed tray and a loom. The stamp shows both the master and the copy in a single impression.

## Export

Run `uv run showcase/icon/export.py` from the repository root. It builds the PNGs, the two-size ICO and the 1280 × 640 social preview. It stages the public set in [assets/brand](../../assets/brand/). To rebuild the [contact sheet](media/contact-sheet.png), append `--siblings PATH`, where PATH contains the Kinopy, kifune and skiss checkouts.

Open [the specimen](index.html) to compare sizes and studies.

## README header

Paste this snippet at the top of the repository README.

```markdown
<img src="assets/brand/mark.svg" width="96" height="96" alt="A stamp lifting from a printed K">

# kTemplate

One template keeps a fleet of repositories in sync.
```
