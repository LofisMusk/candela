# Keyboard shortcuts

Goal: muscle memory from other charting platforms just works. `Mod` = `⌘` on macOS, `Ctrl` elsewhere; `Alt` = `⌥` on macOS. Shortcuts are defined once in `candela-chart` (`keymap` module, planned) and mapped to native menu items/accelerators on each platform. Users can rebind them (stored on the server, synced).

> Each entry should be checked against current platform conventions when the keymap is implemented. Mark verified entries in the code, not here.

## Chart and navigation

| Action | Shortcut |
|---|---|
| Symbol search | start typing any letter on the chart |
| Change interval | type a number (e.g. `5`, `1h`, `1D`) then `Enter` |
| Indicators dialog | `/` |
| Reset chart view | `Alt+R` |
| Invert scale | `Alt+I` |
| Log scale toggle | `Alt+L` |
| Percent scale toggle | `Alt+P` |
| Auto-scale toggle | `auto` button, price scale context menu (no default shortcut; `Alt+A` is "add alert") |
| Fit prices again (auto-scale on) | double-click (double-tap) the price scale |
| Move prices (auto-scale off) | drag the chart up or down, drag or scroll on the price scale |
| Go to date | `Alt+G` |
| Zoom in / out | `Mod+↑` / `Mod+↓`, mouse wheel (the right edge stays), `Mod` + wheel (around the cursor), pinch |
| Scroll | `←` / `→`, drag |
| Scroll to latest bar | `Alt+Shift+→` *(tentative)* |
| Undo / Redo | `Mod+Z` / `Mod+Y` (`⌘⇧Z` on macOS) |
| Save layout | `Mod+S` |
| Fullscreen chart | `Shift+F` |
| Screenshot | `Alt+S` |
| Bar replay: next bar | `Shift+→` |
| Bar replay: play / pause | `Shift+↓` |
| Add alert | `Alt+A` |
| Close dialog / cancel tool | `Esc` |

## Drawing

| Tool | Shortcut |
|---|---|
| Trend line | `Alt+T` |
| Horizontal line | `Alt+H` |
| Horizontal ray | `Alt+J` |
| Vertical line | `Alt+V` |
| Cross line | `Alt+C` |
| Fib retracement | `Alt+F` |
| Rectangle | `Alt+Shift+R` |
| Measure | `Shift+click` drag |
| Magnet mode (hold) | `Mod` while drawing |
| Constrain angle | `Shift` while drawing |
| Delete selected drawing | `Delete` / `Backspace` |
| Copy / paste drawing | `Mod+C` / `Mod+V` |
| Hide all drawings | `Mod+Alt+H` *(tentative)* |

## Panels

| Action | Shortcut |
|---|---|
| Toggle Pine editor | `Mod+E` *(tentative)* |
| Toggle watchlist | `Alt+W` *(tentative)* |
| Next / previous watchlist symbol | `Space` / `Shift+Space` |
| Paper trading: buy / sell ticket | `Shift+B` / `Shift+S` *(tentative)* |

## Context menus

| Action | Shortcut |
|---|---|
| Open | right-click; `Menu` or `Shift+F10` on a focused watchlist row |
| Move between items | `↑` / `↓`, `Home` / `End` |
| Run the item | `Enter`, or the shortcut shown next to it |
| Close | `Esc` |

## Pine editor

| Action | Shortcut |
|---|---|
| Add to chart / update | `Mod+Enter` |
| Save script | `Mod+S` |
| Toggle comment | `Mod+/` |
| Find / replace | `Mod+F` / `Mod+H` |
