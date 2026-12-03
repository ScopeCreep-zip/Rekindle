# Rekindle brand mark

- `rekindle-mark.svg`: the flame, traced by hand from the desktop icon
  (`logo/rekindle.png`, `src-tauri/icons/`).
- `rekindle-mark-small.svg`: the same flame with two layers, for boxes of 16 px or less.
- `rekindle-wordmark.svg`: the flame and the word "Rekindle".

## Colours

The files carry the mark's shape only. Its colours are the skin's: each stop and the word read a
`--mark-*` custom property (`start`, `mid`, `end`, `highlight`, `shadow`, `word`), which the app
sets from the pack's `mark.<placement>.*` tokens, measured by the importer from the logo art the
mark replaces (`crates/rekindle-skin/src/import/mark_palette.rs`). The outer flame runs `start`
(0), `mid` (0.54), `end` (0.8) to `shadow` (1); the middle layer `highlight`, `start`, `mid`; the
core `start` into `highlight`. Opened on their own, with no skin to set those properties, the
files draw the shape in the SVG default black.

## Font in the wordmark

- Font: **Outfit**, SemiBold (weight 600 instance of the variable font), version 1.100
- Copyright 2021 The Outfit Project Authors (https://github.com/Outfitio/Outfit-Fonts)
- Source: https://github.com/google/fonts/tree/main/ofl/outfit (`Outfit[wght].ttf`)
- Licence: SIL Open Font License 1.1, full text in `OFL-Outfit.txt`

The glyphs are outlined to SVG paths (fontTools, HarfBuzz shaping with kerning). No font file
is shipped, and the font is not loaded at runtime.
