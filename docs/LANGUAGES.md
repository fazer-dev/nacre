# Languages and emoji

**Text:** characters the interface font lacks come from the system's Noto fonts (`noto-fonts`, `noto-fonts-cjk`,
`noto-fonts-emoji`). Right-to-left and joining scripts are shaped. The CJK variant follows `LANG` (ja, ko, zh_TW,
zh_HK, otherwise simplified Chinese). Emoji are in colour.

**Emoji picker:** **Super+Period** (changeable in Settings → Keyboard → Shortcuts). Search by English name or browse;
arrows and Enter, or click. It types into the sticky note or application you are using (or copies the emoji when
neither is).

**Keyboard layouts:** Settings → Keyboard.

**Limits:** the caret inside joined Arabic or Indic words is approximate; typing Chinese, Japanese or Korean needs an
input method that speaks `input-method-v2` (none is set up or tested, and its candidate window is not drawn); Glass's
own menus are English only.

Emoji names: Unicode emoji-test.txt, version 18.0, © Unicode, Inc., under the Unicode licence
(<https://www.unicode.org/license.txt>); regenerate with `tools/make_emoji_list.py`.
