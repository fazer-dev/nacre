# Printing

**Print window** (`glass-print FILE`): open it with **Print…** on a file in Files, **Ctrl+P** in Reader and the
Markdown app, **P** while viewing a picture in Photos, or "File: Print…" in the editor's command palette.

Preview of every sheet; printer, copies and collation, pages (all, odd, even, a range), paper, orientation, margins
(text and pictures), one or two sided, colour or black and white, quality, 1 to 16 pages per sheet, scaling, reverse
order, and the printer's own options (tray, media type and so on). **Save as PDF** works without any printer.

It prints PDF files, pictures and plain text (including Markdown source). Other documents: export to PDF first.

**Settings → Printers:** printers and their state, default printer, each printer's settings, test page, pause,
remove, the queue (cancel), searching for printers and adding one (or by address). Changes needing an administrator
open a terminal window.

**Needs** CUPS (`cups`, `cups-filters`; `avahi` to find network printers) and poppler/ghostscript for PDF preview
and page extraction. When CUPS is missing, Glass offers to install and start it. The installer includes these.

**Limits:** the preview is Glass's drawing of the choices (borders a printer adds are not shown); tested against a
stand-in print service only, **never on a real printer**; the browser and other non-Glass applications use their own
print dialogs.
