# Rublens

Escape from Tarkov item prices in an overlay, for Windows (game version 1.3.5).

<p align="center"><img src="docs/img/hover.jpg" alt="Price card of a printed circuit board, next to its tooltip in a container"></p>

Hover an item: a card shows its recent flea price, its 24 h average, the best trader and where to sell it. The card shows up next to the item and never takes the focus from the game.

**[Download the installer](https://github.com/Fofonew/rublens/releases/latest/download/Rublens-Setup.exe)** for Windows 10 or 11.

## Features

### Reading an item

- **Automatic scan.** The cursor rests on an item and the card appears. It goes away when the cursor leaves. Only sure reads are shown.
- **The names of the game.** The picture is compared with the letters of the game font, among the items that exist. Windows text recognition is only used for the rest, such as a name partly hidden.
- **Shift+click.** Reads the short name printed on the icon, without waiting for the tooltip. The click still reaches the game, which moves the item in some screens: the shortcut can be changed.
- **F4 / Shift+F4.** Reads the tooltip or the open inspect window. On an inspect window, the card sticks to the top, on the side with room left.
- **Inspect windows.** When an inspect window opens, its card shows next to it by itself, and stays until the window closes.

<p align="center"><img src="docs/img/inspect.jpg" alt="Inspect window in raid, with the price card on its left"></p>

Once shown, the card stays still while you stay on the item, even when the game's tooltip appears.

### Doubtful names

Some short names are shared by several items ("Bandage", "M62", "Docs"), and some are partly hidden by the icon. Rublens then compares the item's icon with the reference icons of the candidates and keeps the one that clearly matches. On 38 stash screenshots, the icons settled 59 of these reads. When the icons do not settle it, or when the name cannot be read at all, the card waits for the game's tooltip and shows as soon as it opens. If two items have almost the same name, the card is marked as uncertain and gives the other names. A thin bar along the bottom of the item shows that the read is in progress.

A card that may be wrong has a blue stripe instead of a gold one, and lists the other candidates.

Reference icons come from tarkov.dev, only for the candidates of a doubtful read, a few kilobytes each. They are kept on disk.

### Flea or trader

<p align="center">
  <img src="docs/img/card-flea.png" alt="Card advising the flea market" width="380">
  <img src="docs/img/card-trader.png" alt="Card advising a trader" width="360">
</p>

The first row of the card says where to sell. The flea fee is deducted, with the game's formula and the rates from the API.

- The flea is advised when it pays at least 10 % more than the best trader, fee deducted. The threshold can be changed, as well as a minimum gain in roubles.
- Otherwise the card advises the trader and shows the gap.
- Traders pay more at each loyalty level. Rublens reads them in the game: open the list of the traders or the page of one of them, out of raid, and the levels of all of them are known (from 1600×900 up). Until then they come from TarkovTracker, or from you, in the Character tab of the settings.
- The price of a weapon at a trader, marked ≈, is the one with its standard parts. Other parts change it, and so does wear.
- The fee takes the Intelligence Center level and the Hideout management skill into account.

The advice stays off until you set your Intelligence Center level, since the fee depends on it. A line at the top of the settings leads to that setting.

On expensive items the fee can reverse the decision. In the right-hand card above, the LEDX lists higher on the flea than Therapist pays, but brings less once the fee is paid, so the card advises Therapist.

### Prices on the items

<p align="center"><img src="docs/img/stash.jpg" alt="A container with a label on every item: flea or trader, and the price"></p>

F6 shows on every item of the stash, a container or a backpack where to sell it and for how much. F6 again hides the labels, and so does closing the inventory.

- Gold: the flea pays better, with the flea price. Green: the trader to go to, and what they pay. The rules are those of the flea or trader advice, so your Intelligence Center level must be set.
- The price is for one item, not for the stack.
- "Hover": several items share this name and look alike, at different prices. The tooltip tells them apart.
- A price followed by "?": the item has a twin, at about the same price.

Shift+F6 sorts the items instead, with a frame on each: red to sell, with the price; yellow for a quest; blue for the hideout; green for the rest (weapons, gear, medicine, keys). "3/10" means that you have three of the ten to keep.

Rublens remembers what the stash holds: open it and scroll through it once, out of raid. The cards then tell how many you already have. When every use wants items found in raid, only those are counted. The content of the containers is not, nor are the items whose name is not certain. All of it stays on your computer, and a setting turns it off.

Ctrl+F6 shows which map each key is for. The keys of the map last opened in the raid map stand out, in yellow when a quest wants them. The others go dark.

### Price of an offer

<p align="center"><img src="docs/img/offer.jpg" alt="Offer window: the minimum price is 17 777, and a card says that 17 700 was copied" width="620"></p>

In the offer window or the flea list, point at a price and press Ctrl+C. Rublens puts a price just below it on the clipboard (49 233 → 49 200, 36 000 → 35 900), and a card confirms it. Paste it in your offer with Ctrl+V.

- The copied price is a multiple of 100. This is a setting, and 0 keeps the exact price.
- If the price cannot be read for certain, nothing is copied and no card shows.
- Rublens types and clicks nothing in the game. Ctrl+C keeps working as usual elsewhere.

### Items to keep for the hideout and the quests

The card tells what an item is still needed for: a house for the hideout, an exclamation mark for the quests. Each hideout level and each quest has its line, with how many it takes. "4/15" means that you have four of the fifteen, seen in the stash or ticked on TarkovTracker. The band at the top adds them up: "Keep · 3 / 3" means that three must stay in the stash, and that you have them. The Content tab sets how many lines show, and the last one adds up the others. A short mark follows:

- **FIR**: all of them must be found in raid. **2 FIR**: only two of them.
- **not FIR**: bought ones will do.

This mark can be turned off in the Content tab of the settings. A key that opens a door for a quest is marked too.

The same icons show next to the prices on the items (F6).

With a [TarkovTracker](https://tarkovtracker.org/settings#api) token, the quests done and the hideout levels built are left out. The items you ticked there as gathered still show, as "3/3", until the level is built or the quest done. Those already placed or used in raid are left out. The token goes in the Character tab of the settings. The Content tab has a choice for the hideout and for the quests:

- **What is left**: follows your progress. Until it is read, everything shows.
- **Everything**: what the whole game asks for, whatever your progress.
- **Not shown**.

Money, optional objectives and objectives that accept many different items are left out.

### Wiki page of an item or a quest

Point at an item and press F7: its page on the [Escape from Tarkov Wiki](https://escapefromtarkov.fandom.com) opens in your browser. For a key, the page tells which door it opens and where. It works in the stash, in a container, on a tooltip and on an inspect window.

- An item without a known page opens a search for its name.
- On a quest, F7 opens the page of the quest, in the language of Rublens when the wiki has it, else in English. The language can be changed in the Shortcuts tab. It works in the Tasks tab of your character and in the Tasks tab of a trader, on the list and on the open quest. A quest missing from the data opens a search for its name.
- When several items share a name, Rublens asks you to wait for the tooltip rather than open the wrong page.

### Rounds worth keeping

Hover a round or an ammo pack: a colored band at the top of the card tells whether to keep it.

- **★ gold**: your traders do not sell it, and it beats every round they sell you in that caliber. If a trader sells it once unlocked, the card names the level or the quest you miss.
- **✓ green**: the best round your traders sell you.
- **✗ gray**: not needed, you can buy better. The Penetration row names the best round on sale.

Around the penetration, ▲ is the round just better in the caliber and ▼ the one just worse, each in the color of its own band.

Without a band, the round is not judged: no trader level is known yet in this game mode (the card says so), or its name was read with a doubt.

The Ammo tab of the settings chooses what shows: each band and its text, the penetration, the rounds around it, and who sells a locked round. The marks on the price labels are in the Content tab.

The gold and green marks also fill the labels of the prices on the items (F6).

What you can buy depends on your trader levels and quests. Set them in the settings, in one of two ways:

- In the Character tab, with a [TarkovTracker](https://tarkovtracker.org/settings#api) token (read access is enough, one for each mode you play: PvP, PvE, PvP Seasonal). Paste them all in the same field: Rublens knows the mode of each, and lists the three modes with the state of their token. Your Intelligence Center level is then read too. Rublens reads it all again in the background, every 5 minutes by default.
- By hand: the trader levels and the quests in the same tab, where a "?" gives the name of each quest and its wiki page. A value set by hand always wins, so you can correct a tracker that is not up to date.

Rounds are compared by penetration, then damage. Barters, crafts and flea market packs do not count as sold by your traders. The token stays on your computer, in `config.toml`, and is only sent to TarkovTracker.

### Ammo chart

<p align="center"><img src="docs/img/ammo.png" alt="Ammo chart: damage and penetration of three calibers, with the statistics of one round"></p>

F5 opens the ammo chart over the game: damage and penetration of every round, like on tarkov.dev. F5 again, or Esc, closes it.

Type to search a round or a caliber ("m995", "7.62x39 bp"). Every caliber is searched: the rounds found are listed and named, the others go faint on the chart. Esc empties the search.

- Pick up to three calibers in the list, or click a point. They are remembered for the next time.
- Point at a round, on the chart or in the table, to see all its statistics. Click a column to sort by it.
- The armor classes follow the usual rule of thumb: 10 points of penetration per class. The outcome of a shot also depends on the durability of the armor.
- For buckshot, the damage is the damage of one pellet ("8 × 39").

Unlike the cards, this window takes the mouse and the keyboard while you use it. It can be moved by its title bar, and its size is in the settings.

### Raid map

A map opens when a raid loads, and closes when you are back in the menu. If you opened it yourself with F8, it stays open. It opens on another screen than the game if you have one, else in a corner of the game. Move it by its bar and resize it by its edges: the place is remembered.

- Press the screenshot key of the game: the map shows where you are, which way you look, and on which floor. The game writes this in the name of the screenshot. Rublens reads the name, not the image.
- **Layers** turns on extracts, transits, your quests, spawns, bosses, locked doors, switches, hazards, stationary weapons, BTR stops and containers. The names follow the language of Rublens.
- **Layers** also chooses the look of the markers: simple shapes, or icons like those of TarkovTracker.org. With the icons, the spawns of a team are one pin, small signs say what an extract asks for, and close markers become a number: click it for the list.
- The wheel zooms, dragging moves the map, a double click shows it whole. Point at a marker for its details. Each map opens again where you left it, with the same zoom, and so does the window.
- Extracts say what they ask for: a key, an item, a price, a green flare, no backpack… and how often they are open. These conditions are updated once a day, without a new version, and are those of the game mode, season included.
- Your screenshots of the raid are joined by a dotted line: your path. **Layers** turns it off.
- At each screenshot, the map centers on you and zooms in. Both can be turned off, in **Layers** or in the settings.
- The settings can also remove the screenshots of a raid when it ends (off by default). They go to the Recycle Bin. Only those with a position are removed.
- The Quests panel lists the quests of this map, with a search in the language of Rublens or in English. Your open quests are ticked from TarkovTracker. The others are below, with what locks them: tick any of them to show it too. Click a name to see where to go; the others step back. A click on any marker keeps its card open. The card of a quest shows the trader, what to do, the items and the keys. Its buttons open the wiki and take the quest off the map; tick it again in the panel to bring it back.
- Out of a raid, every map is shown above the map, with how many of your quests have something left there and how many items they need. Click one to open it. The name of the map, at the top left, shows or hides them, in a raid too.
- The **Plan** panel prepares the raid. First what to take for the ticked quests of this map: items to leave or to use, markers and keys, with how many your stash holds if Rublens has seen it. Then your quests: click one to see its steps. Click an item or a step to see where it goes.
- Tick an objective once it is done, or press **+** when it takes several, for one of three MS2000 markers. It is no longer asked for, and its marker leaves the map. The card of a quest has the same button. A mistake can be taken back in the panel.
- What you tick is kept on your computer. It is also sent to TarkovTracker if your token has the right to write. This can be turned off in the Character tab.
- The pin at the top keeps the map over the other windows, or not. The button next to it minimizes the map to the taskbar.
- F8 hides and shows the map. The map opens on the one shown last. The game keeps the focus: the map only takes the keyboard while you type a name or a code.
- A setting, off by default, makes Alt+Tab go from the game to the map once F8 has shown it. For this, the game loses the focus for an instant when F8 shows the map.

**Squad.** Create a squad on the map and send the invite code to your mates. From then on, each screenshot shows your position on their maps, and theirs on yours, with its age. A mate in another raid is listed, not drawn. A right click on the map shows a place to the squad, with your color; a right click on it takes it back. Each player shows one place at a time. It stays at the edge of the map when it is out of sight, and goes at the end of the raid. You stay in the squad from one raid to the next, until you leave it. While the map is closed, nothing is sent.

Positions are encrypted on your computer with the invite code, then go through the relay of the project, an [ntfy](https://ntfy.sh) server. The relay sees neither the code, the names nor the positions. It keeps the encrypted messages for 12 hours. It sees your IP address, like any site, and accepts 5,000 messages a day per address. Your squad can use another ntfy server: the address is in the settings, and everyone in the squad needs the same one.

The map images come from [tarkov.dev](https://tarkov.dev) and are downloaded the first time.

### Card or fixed panel

<p align="center"><img src="docs/img/settings-card.png" alt="Card tab of the settings, fixed panel mode" width="820"></p>

By default, the card shows up next to the item. In panel mode, prices always show at the same place on the screen. To place the panel, drag it on the map in the settings, or directly in game once unlocked. When locked, clicks go through it.

### PvP, PvE and PvP Seasonal

Prices follow the mode you pick in the game's main menu. Rublens reads it from the game's own log files, like TarkovMonitor. Each mode has its own prices and its own character: token, trader levels, quests, hideout, Intelligence Center level and Hideout management skill. PvP Seasonal always follows the current season.

You can still switch by hand with Ctrl+Alt+P, which goes to the next mode, from the ₽ icon, or at the top of the settings. The settings show the active mode on every tab, and what you set in the Character tab goes to that mode. A manual switch holds until you pick a mode in the game again.

### Settings

<p align="center"><img src="docs/img/settings-character.png" alt="Character tab of the settings" width="820"></p>

Every change applies at once, without a restart. The preview shows the card at its real size on your game screen. A "?" explains a setting when hovered.

| Tab | Content |
|---|---|
| Character | what each mode has its own: TarkovTracker token, sending of the ticked objectives, hideout, trader levels, quests that unlock rounds |
| Scan | automatic scan (delay, sources, inspect windows, loading bar), comparison of the icons |
| Card | card or panel, position, when the card goes, size, opacity, font, messages, screenshots |
| Content | rows of the card, flea or trader advice, items to keep, price labels |
| Ammo | rounds to keep, texts of the bands, size of the chart |
| Raid map | opening, overview of the maps, place names, look and size of the markers, screenshots folder, relay of the squad |
| Shortcuts | every key and mouse shortcut, step of the copied price |
| General | languages, price refresh, updates, folder of the game, files, reset |

The game language, the resolution, the interface scale and the folders of the game are detected automatically. If the game is not found, for example after a copy by hand, give its folder in the General tab. The interface is available in English and French. A new language is one file in [apps/rublens/locales](apps/rublens/locales).

## Installation

1. Download `Rublens-Setup.exe` from the [Releases](https://github.com/Fofonew/rublens/releases/latest) page.
2. Set the game to **Borderless windowed**.
3. Start Rublens from the Start menu. A "ready" card shows up, then the app goes to the notification area, under the ₽ icon.
4. In the settings, set your Intelligence Center level to get the flea or trader advice.

The installer is not signed yet: SmartScreen asks for "More info", then "Run anyway".

Rublens is installed for your Windows account, in `%LOCALAPPDATA%\Programs\Rublens`, without administrator rights. To remove it, use Windows Settings > Apps > Installed apps. The uninstaller asks whether to delete your settings too.

Version 0.2.0 and earlier were a single file. Their update opens the installer. Your settings are kept, and you can then delete the old `rublens.exe`.

Requirements: Windows 10 (version 2004 or later) or Windows 11, 64-bit. Quest names and names partly hidden are read by the Windows OCR of the game's language, installed with that language in Windows.

## Usage

| Action | Default |
|---|---|
| Quick read (short name on the icon) | Shift+click |
| Turn the automatic scan on or off | Ctrl+Alt+A |
| Hovered item (tooltip) | F4 |
| Inspect window | Shift+F4 |
| Switch PvP / PvE / PvP Seasonal | Ctrl+Alt+P |
| Open or close the ammo chart | F5 |
| Show or hide the prices on the items | F6 |
| Show or hide what to keep and what to sell | Shift+F6 |
| Show or hide the map of each key | Ctrl+F6 |
| Show or hide the raid map | F8 |
| Copy a price just below the pointed one | Ctrl+C |
| Open the wiki page of the item or the quest | F7 |
| Report an item that is read wrong | Shift+F7 |
| Open the settings | double-click on the ₽ icon, or start Rublens again |

Shortcuts only work while the game is in the foreground. A right click on the ₽ icon gives the mode, the automatic scan, the panel, the ammo chart, the raid map, the settings, the price refresh and the logs.

## Troubleshooting

| Problem | Fix |
|---|---|
| No card at all | Set the game to Borderless windowed: Windows cannot draw over exclusive fullscreen. |
| The ready card warns about OCR | Add the game's language in Windows Settings > Time & language > Language & region, with optical character recognition. |
| Half of the items are not recognized | In Settings > General, leave the game language on automatic. |
| Wrong prices (another game mode) | Pick the mode in the game's main menu, or press Ctrl+Alt+P. |
| Something else | Run `%LOCALAPPDATA%\Programs\Rublens\rublens.exe --check` in a terminal and look at the log (see Files below). |

## Updates

The app looks for a new version at start, then every 12 h. A new version is downloaded right away and installed the next time you start the app. To install it at once, use the top of the ₽ icon menu. The downloaded file is checked (size, SHA-256), then the installer runs without a window: the app closes, is replaced and starts again.

To install updates only with a click, clear "Download, then install at the next start" in the General tab of the settings.

## Data and privacy

- Prices and reference icons come from [tarkov.dev](https://tarkov.dev). They are cached and stay available offline.
- The quests of the map and the conditions of the extracts come from [TarkovTracker.org](https://tarkovtracker.org), without an account and at most once a day. The token is not part of these requests.
- No account is needed. No personal data is sent, unless you join a squad: your name and your positions then go to your mates, encrypted, through the relay.
- A report (Shift+F7) is only sent when you click "Send", in a window that shows all of it: a picture around the cursor, what was read there, the sizes of the screen and of the game, the languages, the game mode, the version and your comment. The service that receives it does not keep your address. Its code is in `server/`.
- If you enter a TarkovTracker token, it is sent to TarkovTracker, and nowhere else, to read your progress. If it has the right to write, the objectives you tick on the map are sent there too.
- The app only reads the image of the game window, at the time of a scan, the game's log files to know the mode and the raid, and the names of its screenshots to place you on the map. It does not read the game's memory, injects nothing and never simulates a key.
- Screen captures are not saved. The card is left out of screen captures, so that a read never sees it over the game's text. Untick "Hide the card from captures" to see it in your screenshots and streams.

## Resources

| | |
|---|---|
| Executable | one file of about 10 MB |
| Memory in game | about 45 MB of private memory |
| Reading an item | about 20 ms, capture included |

The overlay is drawn natively (Direct2D), without an embedded browser. The settings window, the ammo chart and the raid map each run in a separate process, closed with them. The map takes about 100 MB while it is open, and nothing out of a raid.

## Files

- Settings: `%APPDATA%\Rublens\config\config.toml`. The file is read again as soon as you save it.
- Log: `%LOCALAPPDATA%\Rublens\data\logs\rublens.log`.
- Application: `%LOCALAPPDATA%\Programs\Rublens`. From a terminal in this folder:

```sh
rublens --check      # diagnostics without any window: game, language, data, shortcuts
rublens --settings   # settings window
rublens --ammo       # ammo chart
rublens --map        # raid map
rublens --console    # log in the console too
rublens --quit       # closes the running application
```

## Development

The code is in Rust. Building, measuring tools, CI and releases are described in [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). The technology study and the roadmap are in [PLAN.md](PLAN.md).

Inspired by [RatScanner](https://github.com/RatScanner/RatScanner). Price and map data: [tarkov.dev](https://tarkov.dev). The raid map takes after [TarkovMonitor](https://github.com/the-hideout/TarkovMonitor) and Stashlight. [MIT](LICENSE) license.

The conditions of the extracts were checked against the [Escape from Tarkov wiki](https://escapefromtarkov.fandom.com/wiki/Map_of_Tarkov). The conditions of each game mode, and the quests of the map, are read from [TarkovTracker.org](https://tarkovtracker.org), with its agreement. The built-in chances to find them open come from its tarkov-data-overlay, under [CC BY-NC 4.0](https://creativecommons.org/licenses/by-nc/4.0/): they cannot be used commercially.

The icons of the map are [Material Design Icons](https://pictogrammers.com/library/mdi/) by Pictogrammers, under the [Apache 2.0](https://www.apache.org/licenses/LICENSE-2.0) license.

The fonts of the windows are [Inter](https://github.com/rsms/inter) and [Geist Mono](https://github.com/vercel/geist-font), under the [SIL Open Font License 1.1](apps/rublens/assets/fonts).

The map images are not part of this repository. They are drawn by Shebuka and the tarkov.dev contributors, under [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/) with additional terms ([tarkov-dev-svg-maps](https://github.com/the-hideout/tarkov-dev-svg-maps)).

Rublens is an independent tool, not affiliated with Battlestate Games.
