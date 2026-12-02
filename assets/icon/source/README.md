# App icon source

The app icon is a creature belting through a grin, in wax crayon on paper: one eye wide and
staring, one narrowed under a heavy lid, and a clenched crescent grin that parts in the middle on
a note. Through the gap runs the sung line as the app draws a take: a scoop into the note, a held
note with vibrato, a glide up.

The look takes its cues from the sleeve of Laurent Garnier's *Unreasonable Behaviour* (2000,
illustrated by Seb Jarnot): the creature too big for the frame, thin crayon lines hatched in one
loose direction with the paper showing through, yellow at the core and red at the rims, empty
eyes and uneven yellowed teeth left as bare paper, ringed by heavy strokes and a little blue
pencil. It's an original drawing and doesn't copy the sleeve.

`icon.html` draws it with code. The crayon strokes are random but come from a fixed seed, so the
same options always give the same icon, pixel for pixel. Open the file in a browser to see it;
`?v=leer` and `?v=peek` show two other studies, `?p=tuned` the greens of the app's in-tune colour.

How the crayon is made: each mark is a few streaky sub-lines (a blunt wax tip), some going back
and forth. Every colour is laid through the same paper grain, fixed to the sheet, and the harder a
stroke presses the deeper into the grain's valleys it reaches, so light strokes break up and heavy
ones go nearly solid. The face is paper the crayon left alone; rims and lips are short strokes
gone over many times, heavier in some places than others.

## Changing it

Edit `icon.html`, then run:

```sh
./render.sh          # the sleeve's reds, oranges and yellows
./render.sh tuned    # or the greens
```

That redraws `../tuned-record.png` (1024 px) and writes the 32 to 512 px PNGs and
`tuned-record.ico` next to it. `256.png` is also the window icon, built into the binary. It needs
Google Chrome (or another Chromium-based browser in `CHROME`) and ImageMagick. Then
`scripts/install-linux.sh` puts the new icon in the application menu.
