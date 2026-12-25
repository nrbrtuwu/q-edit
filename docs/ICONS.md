# Icons

q-edit has its own icons: the drawings in [assets/icons](../assets/icons), made for 16 and 20 pixels on a dark panel.
They are white on nothing; the program tints them.

![All icons with their names](images/icons.png)

## The rules

**Grid.** 20 x 20 units. The drawing stays in the inner 16 x 16, so there is a margin of 2 on every side.

**Lines.** 1.5 wide, round ends, round corners with a radius of 1.5 to 2. At least 2 units of space between lines, or they
run together at 16 pixels.

**Coordinates.** Straight lines lie on whole or half units. On 2, 3, 7, 8, 12, 13, 17, 18 and on 4.5, 5.5, 9.5, 10.5, 14.5,
15.5 they also fall on whole pixels when the icon is 16 pixels large. 5, 10 and 15 only go with each other. 2.5, 7.5, 12.5
and 17.5 are for the edges of solid shapes.

**Solid or line.** Lines, except where a solid shape says it better: play, stop, record, dots, a filled keyframe or star,
and the part of a clip that an editing tool moves.

**Weight.** Between a fifth and two fifths of the 16 x 16 covered. Simple signs (arrows, plus, dots) may be lighter.

### Shapes that come back

| What | How |
| --- | --- |
| Clip, picture | rectangle 14 x 11 with corner 3, 4.5 and radius 2 |
| File | page 11 x 14 with corner 4.5, 3 and a fold at the top right |
| Round things | circle of radius 7 around the middle |
| Square things | 14 x 14 with corner 3, 3 |
| Magnifier | circle of radius 5.5 around 8.5, 8.5, handle to 17, 17 |
| Arrow | open head at 45 degrees, arms of 2 to 2.5 units in tools and 3 to 3.5 elsewhere |

### What they mean

| Sign | Meaning |
| --- | --- |
| Solid block between lines | the clip, or the part of it, that moves |
| Bracket | the edge of a clip or of a range |
| Line from top to bottom | a cut or the playhead |
| Dashes | removed, or a place for something |
| Slash | missing |
| Small x | delete or off |
| Diamond | keyframe |

## Drawing them on screen

`Icon::mask(px)` in [crates/app/src/icons.rs](../crates/app/src/icons.rs) gives an icon at exactly that many pixels as
opacity. It moves the drawing by up to half a pixel to where its lines are sharpest: nobody sees the shift, but a line that is
one bright pixel looks much better than one that is two grey ones. So ask for the size in real pixels (16 at 100 %, 24 at
150 %) and draw the picture without scaling it, on whole pixels.

## Adding an icon

1. Copy a file in `assets/icons` that is close to what you need. The first tag has to stay as it is. Use only `path`, `rect`
   and `circle`. A solid part has `fill="#fff"`, which keeps the round line around it, or `fill="#fff" stroke="none"` for
   sharp corners.
2. Add the name at the end of the list in `crates/app/src/icons.rs`.
3. Look at it in real size and enlarged, and fix what isn't clear at 16 pixels:

   ```
   cargo run -p q-edit --example icon_sheet -- proof target/proof my-icon
   ```

   This also tells you if it leaves the margin, sits off centre, or is heavier or lighter than the others. Without a name it
   shows all icons.
4. `cargo test -p q-edit icons` checks the rules a computer can check.
5. `cargo run -p q-edit --example icon_sheet` renews the picture on this page.

Only original drawings, please: nothing copied or traced from other sets.

## The logo

<img src="../assets/logo-wide.svg" height="72" alt="q-edit">

A q made of a play button and a blade, with the cut between them.

| File in assets | For |
| --- | --- |
| `logo.svg` | the app icon, from 64 pixels up |
| `logo-mark.svg` | the q alone, in one colour |
| `logo-wide.svg` | the app icon and the name, on light and dark backgrounds |
| `project.svg` | the icon of .qedit files |
| `small/logo-16.svg`, `-20`, `-24`, `small/project-16.svg`, `-20`, `-24` | simpler drawings that fill whole pixels at their own size and at twice that |
| `q-edit.ico`, `project.ico` | what Windows shows, with 9 sizes from 16 to 256 |

The colours are #4C8DFF and white, and #B5CFFF for the fold of the page. After a change to one of the svg files, write the
.ico files again and look at the result on dark and light:

```
cargo run -p q-edit --example app_icon
cargo run -p q-edit --example app_icon -- preview target/logo.png assets/logo.svg assets/project.svg
```
