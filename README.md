<p align="center">
  <img src="assets/logo.svg" alt="Rxlsx Viewer logo" width="136" />
</p>

<h1 align="center">Rxlsx Viewer</h1>

<p align="center">
  A lightweight, fast <code>.xlsx</code> / <code>.xls</code> / <code>.xlsb</code> / <code>.ods</code> spreadsheet viewer & minimal editor built with <strong>Rust</strong>, <strong>calamine</strong>, and <strong>egui</strong>.
</p>

## Features
- **Fast native single binary** (~8.8 MB stripped release build)
- **Accurate OOXML styling** via `zip` + `quick-xml`: theme colors with HSL tint math, cell fills, font colors with luminance contrast fallback, bold text, and merged-cell banners
- **Minimal editing & surgical saving (`Ctrl+S`)**: double-click a cell (or press `Enter`/`F2` or edit in the formula bar) and save directly back to `.xlsx`/`.xlsm` while preserving all untouched sheets, styles, themes, merges, and formulas
- **Light (default) & Dark themes** with a toolbar toggle
- **Workbook navigation**: collapsible left sidebar with sheet list & file inspector, plus a scrollable/collapsible bottom sheet tab bar
- **Quality of life**: `Ctrl+F` search with match highlighting, `Ctrl+G` jump to cell/row, `Ctrl+C` copy cell, sticky Row 1 freeze toggle, column auto-fit & resize, zoom (`70%–160%`), CSV export, `F5` reload, recent files, drag-and-drop

## Build & Install

```bash
make build
make install       # installs to ~/.local/bin and adds desktop entry
make set-default   # sets as default handler for .xlsx/.xlsm/.xlsb/.xls/.ods
```

To uninstall:

```bash
make uninstall
```

## Usage

```bash
rxlsx-viewer path/to/file.xlsx
```

Or launch `rxlsx-viewer` with no arguments and open or drag-and-drop a spreadsheet.

## Keyboard Shortcuts
| Shortcut | Action |
| --- | --- |
| `Ctrl+O` | Open file |
| `Ctrl+S` | Save edits to `.xlsx` / `.xlsm` |
| `Ctrl+F` | Find in active sheet |
| `Ctrl+G` | Jump to cell or row (e.g. `D42`, `250`) |
| `Ctrl+C` | Copy selected cell |
| `Enter` / `F2` | Edit selected cell |
| `Esc` | Cancel edit or close Find/Jump bar |
| `F5` / `Ctrl+R` | Reload file from disk |
