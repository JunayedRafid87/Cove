# Widgets from files

A widget can be a small text file. Put it into `%LOCALAPPDATA%\Lighthouse\widgets` (the page Widgets has a button that opens
the folder), or drop it onto that page: it appears in the gallery at once, and changes to it show while the page is open.
A file only describes what to draw; nothing in it can run. If something is wrong in it, its card says what and in which line.
A file with the same name as one that comes with Lighthouse takes its place. Clock styles of Islet work as they are.

```toml
name = "Morning"
width = 260          # 40 to 1600
height = 120         # 40 to 900
glass = true         # false: right on the wallpaper

[[layer]]            # up to 100, drawn in this order
type = "text"
text = "{h}:{mm}"
x = 20               # with align = "left" the left end; otherwise the middle or the right end
y = 44               # the middle of the line
align = "left"
size = 44
weight = 300

[[layer]]
type = "text"
text = "{weekday}, {temp}"
x = 20
y = 88
align = "left"
size = 14
color = "dim"

[[layer]]
type = "ring"
of = "battery"
x = 210
y = 60
r = 26
width = 5
track = 0.15         # how strongly the empty part shows
color = "accent"

[[layer]]
type = "icon"
icon = "battery"
x = 210
y = 60
size = 18
```

## Kinds of layers

| `type` | uses |
|---|---|
| `text` | `text`, `x`, `y`, `align`, `size`, `weight`, `w` (most room it may take) |
| `segments`, `cut` | `text` in segment digits or cut letters: `x`, `y` (middle), `size`, `width`, `r` (space between letters) |
| `ring` | `of`, `x`, `y`, `r`, `width`, `track` |
| `hand` | `of`, `x`, `y`, `length`, `tail`, `width` |
| `bar` | `of`, `x`, `y`, `w`, `h`, `r` (corners), `track`; fills upwards when it is higher than wide |
| `graph` | the processor over two minutes: `x`, `y`, `w`, `h`, `width` |
| `circle`, `rect` | `x`, `y`, `r`; and `x`, `y`, `w`, `h`, `r` (corners) |
| `line`, `ticks` | `x`, `y`, `x2`, `y2`, `width`; and `x`, `y`, `r`, `length`, `count`, `width` |
| `icon` | `icon`, `x`, `y`, `size`: clock, calendar, battery, sun, note, music, wifi, globe, pc, power, bulb, folder, picture, pin |
| `weather` | the sky as a small drawing: `x`, `y`, `size` |
| `image` | `file` (a picture in the same folder), `x`, `y`, `w`, `h`, `r` |

All of them take `color` (`text`, `dim`, `faint`, `accent`, `on accent`, `good`, `warn`, `bad` or `#rrggbb`) and `opacity` (0 to 1).

## Values

In `text`: `{h}` `{hh}` `{mm}` `{ss}` `{ampm}` `{words}` `{greeting}` · `{weekday}` `{wd}` `{month}` `{mon}` (and `{WEEKDAY}` `{WD}` `{MONTH}` `{MON}`)
`{day}` `{dd}` `{year}` `{yearday}` `{yearleft}` `{yearpart}` · `{cpu}` `{memory}` `{memory_used}` `{memory_total}` `{disk}` `{disk_free}` `{battery}` ·
`{town}` `{temp}` `{feels}` `{high}` `{low}` `{weather}` `{rain}` `{humidity}` `{wind}`

For `of`: `hour`, `minute`, `second`, `day`, `week`, `month`, `year`, `cpu`, `memory`, `disk`, `battery`, `rain`, `humidity`.

A widget is drawn again only when what it shows changes. Showing seconds costs the most; leave them out where they are not needed.
