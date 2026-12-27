# What Genga does not do well yet

Version 0.1.0, December 2026. What is listed here is known; the way around it is behind the arrow.

**Characters from pictures**
- Skin under raised arms can have a jagged edge; loose straps and belts bend with the nearest part of the body. → Look at the moves (`genga_look` with `frames`) and choose those without raised arms, or repair the weights in Edit Mode.
- Wide sleeves and open coats stay whole on the arms, but the cut under the arms has a ragged edge, which shows when the arms go up. → A picture with narrow sleeves and a closed coat, or moves without raised arms.
- Aprons, robes and the lower part of coats follow the legs. At full stride the heel can turn up the back of a long robe, and lining and robe show through each other there in small spots. Skirts ride up on a lifted thigh.
- Faces are made from a picture of the head and can blink and open the mouth; where no eyes are found (round black eyes without any white, a closed helmet) or the new head is worse than the old one, the figure keeps its still head and `head.why` says so. Realistic people come out softer than the picture, stylised figures work best. Lids can be a little red. Only tails, plaits and long strands of hair swing.
- The drawn side and back views can change clothes (an apron became shorts) or a weapon (two blades). → `"until": "views"`, look at them, then `"redo": ["views"]` with words for what was wrong, or correct the picture in `steps` by hand.
- A figure holds one thing. With two, a sword and a shield for example, both become one broken object that floats beside the hand. → `"held": false` leaves both away and the hands are empty; make sword and shield as objects of their own. Or take a picture with one thing in the hands.
- A big head that sits on the body without a neck (a frog, a ball-shaped creature) gets a ragged line where the two meet, small dark specks can show at the eyes, and the skin tears at the shoulders when the arms swing. → Nothing helps yet (`"head": false` does not); take a figure with a visible neck.
- A long weapon is sometimes swung with one hand. → `asset.move` with `"weapon": "two_hands"`.
- Arms go around head, belly, armour and hat of the figure that moves. Where it leaves no room at all a hand can still go in a little. `asset.check` names the move and the frame. → Leave that move out, or choose another one.
- Two-legged and four-legged figures are tried out best. Birds, fish, snakes and insects have moves too, but were tested on few models.

**Objects from pictures**
- Doors and lids are found on chests and cars, not on whole buildings. → Name the part: `asset.part`.
- A door or chest exported without its movement stays shut in Godot. The answer says so. → Call `asset.move` before `asset.export`.
- What the picture does not show is guessed. → Give a second picture of the back when it matters.
- Vehicles photographed from behind, glass and thin wires come out badly.

**Ready-made things and nature**
- Glass stays see-through in finished things; car, rocket, spaceship and house have painted windows.
- Very small pieces, such as the digits of a clock, can vanish when a thing is made light. → `asset.part` with `"painted": true` puts them into the texture, or more `faces`.
- Snow is very white; patches of grass and flowers end in a line. Cliffs, reeds and whole landscapes are not in it.
- Building kits are written for Godot only.

**Engines**
- Godot 4 is tested with every kind of asset. Files for Unity and Unreal are written but have not been opened in those programs. Plants for them have no wind.

**The program**
- It runs in Linux (on Windows inside WSL). There is no Windows program yet.
- Not in it, compared with Blender: geometry nodes made by hand in all their variety, fluid simulation, hair styling tools, add-ons made for Blender. Scripts with `bpy` run as far as the operators of Genga cover them.
- Video made with the graphics card's encoder can stop when other programs use the card heavily. Genga notices it after 20 seconds and makes the video again without it.
