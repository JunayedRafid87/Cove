# Writing a scene

A scene is a small picture that is drawn anew for every frame. It is one text file ending in `.scene` in
`%LOCALAPPDATA%\Lighthouse\scenes`; make the folder if it is not there. Open the Wallpapers page again and it is in the list.

```
name = "Slow dusk"
author = "You"
scale = 0.5
fps = 30
---
float3 scene(float2 p, float2 uv) {
    float3 low = float3(0.85, 0.45, 0.30), high = float3(0.08, 0.10, 0.25);
    float cloud = fbm(float2(p.x * 2.0 + Time * 0.02, p.y * 6.0));
    return lerp(low, high, uv.y) + 0.10 * cloud;
}
```

Above the `---`:

| | |
|---|---|
| `name` | Shown under the picture. Without it, the name of the file. |
| `author` | For you. |
| `scale` | Resolution, as a part of the screen's: 0.1 to 1. Soft scenes look the same at 0.35 and cost an eighth. Usual: 0.5. |
| `fps` | At most this many frames a second, 1 to 60. The choice on the page can only lower it. |

Below it is HLSL (shader model 4). `scene` gets a point and gives its colour, red, green, blue from 0 to 1:

- `p`: the middle of the screen is 0, 0; `y` goes from -0.5 at the bottom to 0.5 at the top, `x` from `-Aspect / 2` to `Aspect / 2`.
- `uv`: 0 to 1 from the bottom left.

There is also:

- `Time` in seconds (starts at 24, starts over after six hours), `Size` in pixels, `Aspect`, and `Accent`, the accent colour. A scene that names `Accent` starts over when that colour changes.
- `hash(float2)`, `hash2(float2)`: numbers that look random, 0 to 1. `noise(float2)`, `fbm(float2)`: smooth ones; `fbm` costs four times as much.
- `starfield(p, across, rare)`, `toHsl(colour)`, `fromHsl(hsl)`, `PI`.

## Limits

A scene can only draw. It cannot read files, other windows or the pointer, and it cannot include other files.
It is at most 64 KB, has 20 seconds to be prepared, and is stopped with a notice when frames keep taking longer than
0.12 seconds. The still that becomes Windows' own wallpaper is the first frame, at `Time` 24.

The scenes that come with Lighthouse are in `crates/walls/scenes` and are good to start from.
