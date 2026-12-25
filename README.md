# rho-cursor

A custom cursor of Rho, The Recurrent Dragon, for Hyprland. He replaces the mouse pointer,
flies after it and reacts to what you do.

![Every reaction](docs/reactions.png)

| You | Rho |
| --- | --- |
| move | uncoils and flies after the pointer, then ties himself back into a ρ |
| click left / right / middle | taps with the near / far / both paws |
| drag | stretches out and holds on |
| scroll | bites his tail and rolls as an ouroboros |
| shake gently / hard | purrs / gets dizzy |
| change the volume | roars, louder with more volume |
| open a window | does a quick spin |
| do nothing | blinks, sneezes, and falls asleep after 40 s |

The small ember marks the exact click point. Clicks go straight through to your windows.

## Install

Needs Hyprland with a Lua config (developed on 0.57) and Rust. Volume reactions use `pactl` and `wpctl`.

```sh
cargo install --path .
rho-cursor          # start; Ctrl-C or `rho-cursor quit` to stop
```

To start him with Hyprland and toggle him with Super+Shift+D, add to `~/.config/hypr/hyprland.lua`:

```lua
hl.on("hyprland.start", function() hl.exec_cmd("~/.cargo/bin/rho-cursor") end)
hl.bind("SUPER + SHIFT + D", hl.dsp.exec_cmd("~/.cargo/bin/rho-cursor toggle"))
```

Options: `--size 120`, `--keep-pointer`, `--no-sleep`, `--no-volume`. See `rho-cursor --help`.

### Touchpad and TrackPoint scrolling

Hyprland only reports wheel scrolling to binds. For Rho to roll on two-finger or TrackPoint
scrolling he has to read those devices himself. This rule grants that for touchpads and pointing
sticks, not keyboards. It applies to every program you run, not just Rho:

```sh
sudo cp contrib/70-rho-cursor.rules /etc/udev/rules.d/
sudo udevadm control --reload && sudo udevadm trigger --subsystem-match=input
```

## Good to know

- With the arrow hidden, you don't see text or resize cursor shapes. `--keep-pointer` keeps them.
- If the pointer is ever missing, run `rho-cursor quit`. A helper process already does this when Rho crashes or is killed.
- He is a normal overlay, so he appears in screenshots and recordings.

## How it works

| File | What's in it |
| --- | --- |
| `rho-prototype.svg` | the design; head, paws and flame are drawn from it directly (rebuild after editing) |
| `src/rig.rs` | the body, one ribbon whose tangent angles are blended between poses, and all drawing |
| `src/knot.rs` | the resting ρ, traced from the SVG by `tools/trace_knot.py` (needs numpy; rerun after editing the body) |
| `src/brain.rs` | reactions to the mouse |
| `src/hypr.rs` | runtime binds, pointer position and hiding the arrow, over Hyprland's sockets |
| `src/overlay.rs` | the click-through Wayland surfaces |
| `src/touch.rs` | optional touchpad scrolling |

`cargo test` checks the logic; `rho-cursor sheet out.png` draws the picture above.

Inspired by [cat-cursor-xi](https://cat-cursor-xi.vercel.app/),
[brocketdesign/cat-cursor](https://github.com/brocketdesign/cat-cursor) and
[himself65/Mona](https://github.com/himself65/Mona). The move list and some reaction timings
follow brocketdesign's version; the code and art are Rho's own.
