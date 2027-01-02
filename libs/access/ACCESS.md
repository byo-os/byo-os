# byo-access

What helps people to use a computer in other ways, without any devices, screens or files, so that all of it can be tested. The compositor and
[`byo-accessibility`](../../services/accessibility/ACCESSIBILITY.md) use it.

| Module | |
|---|---|
| `colors` | Filters for colors, as matrices for sRGB |
| `steady` | A pointer without shaking (a One Euro filter: slow movements are smoothed, fast ones come at once), and one that holds still for clicks |
| `keys` | Keys that stick, have to be held, or don't count twice, and the number pad as a mouse |
| `rotor` | What is in a window as a list of elements, ways to go through it, and gestures of fingers for that |
| `speech` | Text as it should be read aloud |
| `commands` | What someone has said: which command it is, and which name is meant, also if it isn't quite the same. Grids with numbers |
| `scan` | Switch Control (rows, then items, or two lines), and Dwell Control |
| `face` | A pointer from the places of eyes, nose and mouth, or from where someone looks |
| `cues` | Dots that move as a car does |
| `phobias` | Which emoji and pictures someone doesn't want to see |

## Text for reading aloud

`speech::readable` is for what people write in social media, chats and names, which is often awful to listen to:

- Letters that are mathematical symbols, in circles, small capitals and so on are ordinary letters again.
- Single Cyrillic or Greek letters in a Latin word that only look like Latin ones become those.
- Marks on top of each other (“Zalgo”) are limited to two, and what nobody sees is left out.
- The same emoji several times is said once, with how often. So are long rows of the same character.
- `#ThisIsATag` is read as words, an address as the name of its server, and long codes only as such.
- Drawings made of characters are announced instead of read.
- Text that is too long is cut. More of it can be read line by line.

`by_language` divides text into parts of one language each, so that each gets a voice for that.

## Sources

The matrices for color blindness follow the usual way of daltonizing: what is lost in a simulation is added to the channels that someone can see.
