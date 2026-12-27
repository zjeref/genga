# From a story or a manga to a film

You read, write and direct; Genga draws, acts, speaks and cuts. A story lives in the document and, readable, in its own folder: `story.json`, `script.txt`, `voice/`, `film/`, `look/`. It can be left and taken up again at any time: `story.info {}` tells where it stands, `story.check {}` what is still open, the most important first.

Two ways to begin: a story with pictures (next chapter), or pages of a manga (chapter "Manga"). Then voices, sheet, film.

Two stops for the user: the sheet with the first cut (story, people, places, timing), later the keys (the look). With `"auto": true` in `story.new` there are none.

## Story and pictures
1. **Look** at every picture of the user. Who is it, how old, what hair, eyes, clothes? Which place, which light?
2. **Begin.** The user's words whole, and what every picture shows:
```json genga_run
{"ops": [{"op": "story.new", "title": "Four O'Clock", "seconds": 60, "again": true,
  "text": "Mira repairs clocks. An old man brings her a watch that stopped forty years ago."}]}
```
3. **People.** One call for each, after their picture; you choose the words, the colours are measured. The answer shows picture and figure side by side: compare haircut, eyes, clothes, age, and call again with what has to change.
```json genga_run
{"ops": [{"op": "character.like", "name": "Mira", "image": "mira.png", "side": "three_quarter left", "size": "medium_close",
  "look": {"gender": "female", "age": 16, "hair": {"style": "bob", "fringe": "blunt"}, "outfit": "casual"},
  "voice": "a girl of 16, bright and quick, a little hoarse", "role": "repairs clocks"}]}
```
   `side`, `angle` and `size` say how the picture shows the person, `box` where, so that both can be compared.
   Without a picture: `story.set {"cast": {"Tomas": {"gender": "male", "age": 72, "outfit": "suit", "voice": "an old man, deep and slow"}}}`. `character.presets` lists the words.
4. **Places.** `place.like` either builds the place from operators beside the picture (best: people walk, sit, open doors in it), or, without `build`, makes the picture itself the place around the people (fast; for a street, a field, a view; best without people, and with an empty foreground, because the ground is laid flat; the camera should not travel far, and `extreme_wide` shows that the picture repeats). A built room needs four walls and a ceiling: the camera goes to every side of the people and keeps inside by itself. 7 x 6 m is a good size for a talk.
5. **Script.** Scene by scene, as lines of a film script (guide: script). Every scene begins with where everybody stands and with a wide shot.
```json genga_run
{"ops": [{"op": "story.set",
  "cast": {"Mira": {"preset": "girl", "voice": "a girl of 16, bright and quick"}, "Tomas": {"gender": "male", "age": 72, "outfit": "suit", "voice": "an old man, deep, slow and kind"}},
  "places": {"Workshop": {"build": [
    {"op": "object.add", "type": "cube", "name": "Floor", "size": [8, 6, 0.2], "location": [0, 0, -0.1], "color": "#9a7450"},
    {"op": "object.add", "type": "cube", "name": "Back wall", "size": [8, 0.2, 3], "location": [0, 2.6, 1.5], "color": "#d9c7a4"},
    {"op": "material.toon"}, {"op": "light.rig", "preset": "anime_sunset"}]}},
  "scenes": {"The watch": {"place": "Workshop", "script": [
    "Mira at [-0.6, 0] facing Tomas",
    "Tomas at [0.6, 0] facing Mira",
    "MUSIC sad",
    "SHOT wide of Mira and Tomas, push in",
    "SHOT medium close of Tomas, over Mira",
    "Tomas (sad, to Mira): It stopped forty years ago.",
    "SHOT close up of Mira",
    "Mira (gentle, to Tomas): Leave it here. I will try."]}}},
  {"op": "story.check"}]}
```

## Voices
```json genga_run
{"ops": [{"op": "voice.list"}]}
```
- `voice.setup {}` lists what has to be loaded, how big and under which licence. Show it to the user; after their yes: `{"confirm": true}`. Without it the film has subtitles and moving lips and lasts as long as the text needs.
- A voice is made from words, never after a real person: `voice.cast {"voices": {"Mira": "a girl of 16, bright and quick, a little hoarse"}, "takes": 3}`. You cannot hear: give the user the files, and keep their choice with `{"Mira": {"seed": 2}}`. The answer tells the `pitch` in Hz (a woman 165 to 260, a girl up to 330, a man 80 to 160) and calls a voice `doubtful` that does not fit its description.
- `voice.say {}` speaks every line, always in the voice of its person, with the feeling that stands in the script. A line that changes is the only one spoken anew. English, Japanese, Chinese, Korean, German, French, Russian, Portuguese, Spanish, Italian.

## The sheet
```json genga_run
{"ops": [{"op": "story.sheet"}]}
```
Cast beside their pictures, places, a frame of every shot with who says what (for a manga beside its panel). Ask of every frame: who speaks, where are we, what happens? The answer lists `faults` that can be measured. Others: somebody hidden behind somebody, a head cut off, a wall in the way, sky where a wall should be, three close-ups in a row. Change the lines, call it again.

## The film
| `story.film {"quality": ...}` | What you get | For |
|---|---|---|
| `animatic` | the whole film small, with voices, music, subtitles; minutes | story, timing, acting: **show it with the sheet and wait for a yes** |
| `keys` | one drawing per shot in full size, painted when a painter is installed | the look: show it |
| `preview` | painted keys in their time, or the moving film in two thirds of its size | last look before the long work |
| `final` | the film | |

- Shots that have not changed are kept, a stopped film goes on with the same call, `minutes` does it in portions. `scenes` makes only a part, `again` makes scenes anew.
- `final` draws the movement anew by a video model when `gen.setup {"for": "guided"}` is installed: about 8 minutes of the graphics card for one second of film. It tells the time first and starts with `"go": true`. Without a painter Genga draws the film itself, in minutes.
- `look` tells the painter how it should look: "hand-drawn anime film, soft evening light, painted background".

## Manga: the other way to begin
Steps 1 to 5 take the place of the chapter "Story and pictures"; voices, sheet and film are the same.

1. **Open the pages.** Pictures, a folder, .cbz or .pdf. Genga finds panels and bubbles and numbers them in reading order: `rtl` (Japanese, default), `ltr` (comics), `webtoon` (one long strip). Pages of two facing sheets are recognised by their shape.
```json genga_run
{"ops": [{"op": "file.new"}, {"op": "manga.open", "files": ["page1.png", "page2.png"], "direction": "rtl", "title": "The Letter"}]}
```
2. **Look at every page** that comes back. A wrong frame or order is put right by `manga.fix {"page": 3, "merge": [[4, 5]], "order": [2, 1, 3, 4]}`. Dense old pages and painted pages without frames need this most.
3. **Read panel by panel.** `manga.panel {"page": 1}` shows them large with numbered bubbles. Write down what you see, all panels of a page in one call:
```json genga_run
{"ops": [{"op": "manga.read", "panels": {
  "p1.1": {"scene": "The last day", "place": "Library", "who": ["Aya", "Ren"], "size": "wide", "starts": ["Aya at [-0.6, 0] facing Ren", "Ren at [0.6, 0] facing Aya"], "says": [{"who": "NARRATOR", "text": "The last day before summer."}]},
  "p1.2": {"who": {"Aya": [0.3, 0.2, 0.7, 1]}, "says": [{"who": "Aya", "to": "Ren", "text": "Somebody left a letter in here.", "how": "surprised"}], "does": ["Aya looks down"]},
  "p1.3": {"skip": "title"}}}]}
```
   - `says` word for word, bubble by bubble in the printed order. A tail points at who speaks; a box is the NARRATOR; a cloud is `thought`; a jagged bubble is `shouting`, a dashed one `whispering`.
   - `who` with a box around each person (0 to 1 in the panel) frames the shot like the drawing. `does` is what happens between this panel and the next, in lines of a script.
   - Speed lines, white flash, shaking: `effect`. Drawn sound words: `sound` with the sound itself ("rain", "footsteps"), not the letters.
4. **People and places**: `character.like {"name": "Aya", "panel": "p1.2", "look": {...}}` puts the panel beside the figure. Black and white has no colours: choose them once, they stay.
5. **`manga.script {}`** makes one shot of every panel, in the printed order, framed like the drawing, as long as its size and its words want. Then read it with `story.info`, and write in what a film needs between the panels: who walks where, looks, a pause.

`story.check` counts panels, tells which are unread or left out, whether the order is the printed one and whether every line is word for word.

## What makes it a film
- A minute of film is 120 to 150 spoken words at most; half of it is better. Cut what the picture shows already.
- Wide, then closer, and wide again when somebody comes or goes. The listener's face during the most important line.
- Let people do something in every scene: give, take, turn away, sit down, run.
- One strong moment per scene, one second of silence after it.
- The last picture stays a little longer than you think.
