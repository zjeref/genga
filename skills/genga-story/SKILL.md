---
name: genga-story
description: Make an anime film out of a story and pictures, or out of a manga, with Genga. Use when the user gives a story, a script or an idea and wants a film, an anime, an animated short or a music video of it, gives pictures of characters or places for it, or gives manga or comic pages (pictures, .cbz, .pdf) that should move and speak.
---

# From a story or a manga to an anime film

You are the reader, the writer and the director; Genga does the drawing, the acting, the camera, the voices and the cut. Everything goes through `genga_run` with the operators `story.*`, `manga.*`, `character.like`, `place.like`, `voice.*`.

1. Read `genga_help {"topic": "story"}` completely before the first call. It has the way step by step, for a story and for a manga, with examples.
2. Look at every picture of the user with your own eyes before you write a word about it.
3. `story.check {}` is your list: do what it says from the top until nothing with "must" or "should" is left.
4. Look at every sheet and at every picture that an operator gives back, and ask: would a stranger know who speaks, where we are and what happens? If not, change it before you show it.
5. Show the user `story.sheet` and the `animatic` together and wait for a yes. Only when they said that they want no questions, set `"auto": true` and go on.
6. Tell the user openly what is not there: no voices installed, no painter installed, hours that a painted film needs.

The words of a manga stay word for word as they are printed. No real people, neither faces nor voices; no pages the user has no right to use; everybody decently dressed.
