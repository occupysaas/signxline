# Fonts for the tests

Parts of Noto fonts with only the letters that the tests need, and with
another name. No program contains them. They are under the SIL Open Font
License 1.1: the notices are below, and the licence is in [OFL.txt](OFL.txt).
None of them has a reserved font name.

| File | From | SHA-256 of the source |
|---|---|---|
| `arabic-regular.ttf` | `NotoNaskhArabic/full/ttf/NotoNaskhArabic-Regular.ttf` in [NotoNaskhArabic-v2.021.zip](https://github.com/notofonts/arabic/releases/download/NotoNaskhArabic-v2.021/NotoNaskhArabic-v2.021.zip) | `6c050ab9bd087d69b733c505a7576e60c528c2f33cd7b91005a5bd7da4514032` (zip) |
| `arabic-bold.ttf` | `NotoNaskhArabic/full/ttf/NotoNaskhArabic-Bold.ttf` in the same zip | as above |
| `han.otf` | [NotoSansSC-Regular.otf](https://github.com/notofonts/noto-cjk/raw/Sans2.004/Sans/SubsetOTF/SC/NotoSansSC-Regular.otf) of noto-cjk, tag `Sans2.004` | `faa6c9df652116dde789d351359f3d7e5d2285a2b2a1f04a2d7244df706d5ea9` |
| `nastaliq/a-nastaliq.ttf` | `NotoNastaliqUrdu/full/ttf/NotoNastaliqUrdu-Regular.ttf` in [NotoNastaliqUrdu-v4.000.zip](https://github.com/notofonts/nastaliq/releases/download/NotoNastaliqUrdu-v4.000/NotoNastaliqUrdu-v4.000.zip) | `0725a7a9dfd450961b18227445cc9a5d21624d68b1f88fa52e4c6a0fe7576728` (zip) |
| `devanagari/a-sans.ttf` | `NotoSansDevanagari/full/ttf/NotoSansDevanagari-Regular.ttf` in [NotoSansDevanagari-v2.007.zip](https://github.com/notofonts/devanagari/releases/download/NotoSansDevanagari-v2.007/NotoSansDevanagari-v2.007.zip) | `820c7da45b1e63562cb41c0a8cac5d9a4202312043a3a040ed1325857ef469b1` (zip) |
| `devanagari/b-serif.ttf` | `NotoSerifDevanagari/full/ttf/NotoSerifDevanagari-Regular.ttf` in [NotoSerifDevanagari-v2.006.zip](https://github.com/notofonts/devanagari/releases/download/NotoSerifDevanagari-v2.006/NotoSerifDevanagari-v2.006.zip) | `b823456dfaf6ef8b438eeb906da42effe01927add1e3416ecc86c99c5f1cf098` (zip) |
| `gondi/a-masaram.ttf` | `NotoSansMasaramGondi/full/ttf/NotoSansMasaramGondi-Regular.ttf` in [NotoSansMasaramGondi-v1.005.zip](https://github.com/notofonts/masaram-gondi/releases/download/NotoSansMasaramGondi-v1.005/NotoSansMasaramGondi-v1.005.zip) | `202202597b9a6e91f658e13409239c90664d04809d1c6b045af5042296228a2c` (zip) |
| `gondi/b-gunjala.ttf` | `NotoSansGunjalaGondi/full/ttf/NotoSansGunjalaGondi-Regular.ttf` in [NotoSansGunjalaGondi-v1.004.zip](https://github.com/notofonts/gunjala-gondi/releases/download/NotoSansGunjalaGondi-v1.004/NotoSansGunjalaGondi-v1.004.zip) | `970bd98e16781d8509dc133a3390031ed40c26259f23b6a463a47eddafc66a61` (zip) |

- Devanagari: Copyright 2022 The Noto Project Authors (https://github.com/notofonts/devanagari)
- Masaram Gondi: Copyright 2022 The Noto Project Authors (https://github.com/notofonts/masaram-gondi)
- Gunjala Gondi: Copyright 2022 The Noto Project Authors (https://github.com/notofonts/gunjala-gondi)
- Nastaliq: Copyright 2014, 2022 The Noto Project Authors (https://github.com/notofonts/nastaliq)
- Arabic: Copyright 2022 The Noto Project Authors (https://github.com/notofonts/arabic)
- Han: © 2014-2021 Adobe (http://www.adobe.com/).

They were made with the subsetter of fontTools 4.69.1 (MIT), all layout
features kept and hinting dropped. The Arabic ones have the space, U+0621 to
U+063A and U+0640 to U+0652; `han.otf` has the space and "李小龙".
`colour/han-colour.otf` is `han.otf` with "龙" as a coloured glyph (`COLR`),
`blank/han-blank.otf` is `han.otf` with an empty outline for "小", and
`scripts/two-scripts.ttf` is `arabic-regular.ttf` whose shapes of "ا" and "د" also
stand for the Hebrew letters U+05D0 and U+05D1. `variable/arabic-variable.ttf` has
the letters of "محمد سلام" from `NotoNaskhArabic/full/variable-ttf/NotoNaskhArabic[wght].ttf`
in the same zip, with its weight axis.
`nastaliq/a-nastaliq.ttf` has the letters of "محمد پاکستان" and U+0640; most of its
characters are mapped to blank glyphs, as in the source. `composed/a-composed.ttf` has
those of "قران", U+0622, U+064F, U+0651 and U+0653 from `NotoNaskhArabic-Regular.ttf`, with an empty
outline for U+0622 and no rules that take it apart (`ccmp`).
`deleting/a-deleting.ttf` has the letters of "محمد رس" from the same font, and a rule that
deletes "ح". `devanagari/a-sans.ttf` has the letters of
"सिंह अङ्कको अॅड." and U+25CC, and `devanagari/b-serif.ttf` those of "सिंह".
`blank-letter/a-blank-letter.ttf` has the letters of "सिंह" from
`NotoSansDevanagari-Regular.ttf`, with an empty outline for "स".
`gondi/a-masaram.ttf` has U+11D0C, U+11D0D and the virama U+11D45, and
`gondi/b-gunjala.ttf` has U+11D6C, U+11D6D and the virama U+11D97; both viramas are
blank, as in the sources. `mark/a-kana.otf` has "かが" and U+3099 from
`NotoSansSC-Regular.otf`, with an empty outline for U+3099, and `mark/b-damma.ttf` has
the letters of "محمد" and U+064F from `NotoNaskhArabic-Regular.ttf`, with an empty
outline for U+064F.
