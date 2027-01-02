**English:** Download `Solis.msi` to install, or `solis.exe` to run without installing (`solis-arm64.exe` on ARM PCs). Windows may show a SmartScreen warning because the files are not code-signed yet: choose *More info > Run anyway*.

**Türkçe:** Kurmak için `Solis.msi`, kurmadan çalıştırmak için `solis.exe` indir (ARM bilgisayarda `solis-arm64.exe`). Dosya henüz imzalı olmadığı için Windows SmartScreen uyarısı gösterebilir: *Ek bilgi > Yine de çalıştır*.

### New in 1.9.0

- **Folder pins:** pin a folder, drive or network share to the bar (right-click the bar, *Pin a folder*); click it to list what is inside
- **Recently closed:** a widget lists the apps you closed since Solis started; click one to open it again
- **Open all:** an app folder can now open every app in it with one click
- Notification, mail, reminder and agenda times follow your Windows 12 or 24 hour setting

### New in 1.8.1

- **Uptime Kuma:** clicking a monitor in the card opens that monitor's page
- Fixed: on a vertical bar the clock was cut off; AM/PM now has its own line

### New in 1.8.0

- **Uptime Kuma:** a widget shows how many monitors are up, or how many are down and which one first; its card lists them all, down ones on top
- **Connections:** a new settings page for your Kuma address and API key (create one in Kuma under *Settings > API Keys*). Both are kept in Windows Credential Manager, not in Solis' files or backups. Over `http://` the key crosses your network unencrypted
- **Backup warning:** if the weekly backup is missing or more than 8 days old, Solis makes it again, and tells you how long you have gone without one if that fails

### New in 1.7.0

Includes [Solis 1.5.0](https://github.com/canraenn9/solis/releases) by canraenn9.

- **From upstream:** redrawn cards, finished downloads on the island, one-click sign-in codes, a virtual desktops widget, QR codes, game mode, music bars that follow the sound, theme codes
- **Calendar colour:** opened from the clock, it now takes the clock's colour
- Fixed: notices without a colour of their own showed pink; they now follow your theme
- **Tray arrow** sits left of the tray icons, as in Windows; a switch puts it back on the right
- **One settings backup:** a single `.solis` file, now also holding your looks, program choices and Start button images. The weekly backup writes the same file
- A backup folder made by 1.6.0 or earlier can't be loaded with *Restore*: make a new one after updating

### New in 1.6.0

- **Clock opens the calendar:** a switch in *General*
- **Your own programs:** choose what Screen snip, Task Manager and File Explorer open, or go back to the Windows default
- **Weekly settings backup** to a folder you pick (a NAS works), with *Back up now* and one previous copy kept
- **Icon background:** pill, square or none
- **Dragging** quick settings and keys now shows what you are moving and where it will land
- Fixed: overlapping icons, right-click on tray icons, island temperature units and a clipped clock menu

### New in 1.5.0

Includes [Solis 1.4.0](https://github.com/canraenn9/solis/releases) by canraenn9, on top of everything this fork already had.

- **From upstream:** icons-only bar style, your own gradient theme, GIFs without a key, notification badges and placement, a new settings window and right-click menu, custom shortcuts, keyboard layout widget, weather units, many more languages, an ARM64 build and a smaller exe
- **Settings:** this fork's switches now sit on the *Bar* and *General* pages, with backup, export, import and *Go back a version* under *General*
- The fork's own texts show in English in the newly added languages
- `SHA256SUMS.txt` lets you verify your download

### New in 1.4.4

- **Installer:** `Solis.msi` installs for your account, with a Start menu shortcut and an entry in *Installed apps*
- **Button order:** in the quick settings edit mode, drag your buttons and keys into place
- **Tray order:** drag icons along the bar to rearrange them
- **Go back a version** from *Behavior > System*, and your settings are copied before every update
- **Weekly update check** (off by default): a dot appears on the quick settings button

### New in 1.4.3

- **Each screen, its own apps:** a bar shows the windows on its screen; pinned apps stay on all bars
- **Tray icons on the bar:** drag an icon from behind the arrow onto the bar, drag it off to put it back
- **Tidier settings:** *Behavior* is split into Bar, Weather, Start and System
- **Settings backup:** export and import your layout, pins, hidden apps and button images (*System*)
- Fixed: auto-hide did nothing on a screen with another screen beyond its edge

### New in 1.4.2

- **Island:** choose weather or time, with an animated weather icon when you point at it
- **Auto-hide speed:** fast, normal or slow
- **One clock format:** sunrise and sunset follow the 12 or 24 hour switch
- Your button's third state stays lit while Start is open
- The previous version is kept as `solis-previous.exe` when you update
- Fixed: the Windows account picture was missed when the PC maker had set it

### New in 1.4.1

- **Weather timeline** in 12 or 24 hour, a switch in *Behavior*
- **Names on hover** for the buttons of the notification card
- Fixed: a clear sky read *On* in English

### New in 1.4.0

A personal fork of [Solis](https://github.com/canraenn9/solis). Updates now come from this repository.

- **Hide apps from the bar:** right-click an icon, *Never show on taskbar*
- **Weather** in Fahrenheit and mph
- **Always auto-hide**, and a switch for the most used apps in Start
- **Your picture** in Start, from your Windows account or a file
- **Start button images:** import your own from a folder
- The island shows the weather or your next reminder instead of a second clock
- Start's full list shows apps only; documents and command shortcuts appear when you search
- Fixed: *Open file location* did nothing for some apps

### New in 1.4.0

Happy New Year from Solis!

- **Icons only:** a new bar style that leaves just the icons of your apps. No widgets, no islands, no dark strip. Pick it in *Look*; switch back and everything is where it was
- **Mix your own gradient:** besides the 32 themes you can now paint the bar yourself. Click to add a color, drag to move it, pull it down to remove it
- **GIFs without a key:** Win+V finds GIFs with no sign-up and no key. It also has 1,923 emoji, 5,194 symbols and 539 kaomoji now
- **Win+V keeps the formatting** of what you copied. **Shift+Enter** pastes plain text
- **Start:** the dynamic island sits at the top with your music and the date, apps can be put in folders, and dragging is smooth
- **Badges** on your apps show how much is unread
- **A new settings window and right-click menu:** *Widgets*, *Look*, *Bar*, *Notifications*, *Shortcuts* and *General* are one click away
- **Your own shortcuts** for Start, search, clipboard, Alt+Tab and more
- Choose where notifications appear
- **54 languages,** up from 11
- Solis can follow the accent color of Windows
- New widget: your keyboard layout. Click it to change the layout
- Weather in °F and mph if you like
- Hide a widget on one screen only. The night light now works for each screen by itself
- **For PCs with ARM processors:** `solis-arm64.exe`. It has not been tried on a real ARM PC yet, so please report what you see
- The file is 24 MB instead of 38 MB. `SHA256SUMS.txt` lets you check your download
- Fixed: the bar disappeared after pressing *Show desktop*
- Fixed: windows of apps that run as administrator could not be minimized or brought back from the bar
- Fixed: missing tray icons, brightness that sometimes did not change, and Start opening on the wrong side of the bar
- Fixed: widgets that did not fit are no longer cut off, and a vertical bar looks tidy

### New in 1.3.1

- **Mail arrives sooner:** a lost connection to your mail server is now noticed within about a minute, Solis reconnects as soon as your network changes, and it looks at the inbox at least every four minutes
- **Tray apps open their own menu:** right-click now works for more apps, also for those that started before or together with Solis. If an app still does not answer, Solis offers to close it for you
- **Volume at the top:** in full screen, or whenever the dynamic island is not visible, the volume shows in a new pill at the top center of the screen
- Fixed: the "Pinned" heading stayed over the results when you started typing in Start

### New in 1.3.0

- **AI limits:** a new widget shows how much of your Claude Code, Codex and Antigravity limits is used and when they reset. It asks the programs already on your PC: no key, no permission windows, and Solis never reads your sign-in. Add it from *Edit the bar > Tools*
- **Energy saver** button for the quick panel, turned on and off with one click like in Windows
- **Calm mode** in *Behavior*: the sun, the lights and the music bars stay still, and Solis uses far less CPU. It is off by default. While energy saver is on, this happens on its own
- **Quicker feel:** panels, menus and icons move about 30% faster
- Turn the mouse wheel over the dynamic island to change the volume of your PC, also while music plays
- With several screens, each bar now hides only when a window fills its own screen
- The bar styles have new names: Droplet, Mist, Quartz, Fog, Lake, Air and Classic

### New in 1.2.0

- **A new Start screen:** pinned apps, the ones you use most and the full list, like you know it from Windows. Start typing and it searches. Right-click an app to pin it, run it as administrator, open its folder or uninstall it
- **Bar styles:** pick a ready-made look in *Edit the bar*: Droplet, Mist, Quartz, Fog, Lake, Air or Classic
- **32 themes,** seven of them in two colors
- **The dynamic island does more:** the cover of your music spins like a record and the island takes on a dark shade of the album's color. The stopwatch and alarms show up there, and you can dismiss a ringing alarm from it. The previous and next buttons have small animations
- **New widget logos:** the widgets have their own drawn logos instead of simple symbols
- **Korean:** Solis now speaks 11 languages
- **Lights instead of snow:** the New Year effect is now a string of glowing lights. Turn it on in *Behavior*
- Drag apps out of folders, and put them right next to Start and Files
- The quick panel has two clear tabs, and its shortcut buttons have names
- A widget's color now also applies to the card it opens, and more widgets follow their color
- App icons are sharp at every size and no longer look dark
- Fixed: the microphone level slider, the clear button in notifications and the hat of the sun
- A blurred square could show around cards on some PCs. The likely cause is fixed; please report it if you still see it

### New in 1.1.0

- **Liquid glass:** the glass themes have a new look, with a bright edge and soft light on the bar, the panels, the cards and every window
- **The dynamic island does more:** volume keys show the level in the island instead of the Windows volume box, and new notifications and mail appear in it for a few seconds. Both can be turned off in *Behavior*
- The island panel is wider, with three cards side by side
- **New Win+V:** emoji, kaomoji and symbols next to your clipboard history
- **Mail:** read, answer and write mail from a card. Your app password stays in the Windows vault on your PC
- **Window layouts:** save a set of apps for work, study or games and open them all in their places with one click
- **Notifications, agenda, notes and calculator** open right above the bar
- The quick panel has a second page with small shortcut buttons
- Hold and drag a widget to move it, no edit screen needed
- Turn the mouse wheel over an open app to change only that app's volume
- New Alt+Tab, with the chosen window large in front
- File Explorer, Settings, folders and the Recycle Bin use their original Windows icons
- The little fox left. The smiling sun of Solis lives on the bar now: it hops, winks, dances to music and sleeps at night. Add it from *Edit the bar > Tools*
- Solis now closes the empty gap that could stay between the bar and the windows

### New in 1.0.8

- **New widgets:** Epic's free game, Steam deals, how long you use each app (kept only on your PC), and a little fox that lives on your bar
- **New Year effect:** snow on the bar. It is off by default, turn it on in *Behavior*
- **The app row grows as you open apps.** When space runs out, the icons move closer together and the rest go into a "+N" button, so no app disappears
- The dynamic island now opens when you click it, not when the mouse passes over it
- Restart, shut down, sleep and lock are together behind one power button, with their names
- The clock shows seconds. Right-click it to turn them off
- Right-click the Start icon to change its color
- The clock with seconds follows your Windows time format, including AM/PM
- Moving the mouse no longer steals your selection in Alt+Tab
- App icons that Windows could not give at first now come back on their own, also after an app updates itself
- Smoother edges on rounded corners
- Fixed the empty gap that could stay at the screen edge after moving the bar or restarting Solis

### New in 1.0.7

- **A color for each widget:** right-click a widget on the bar and choose *Color*
- New shape in every theme: a bright thin edge, a soft shadow and a rounded glass ground behind the icon you point at
- Fixed closed pinned apps showing a blank icon until you opened them.

### New in 1.0.6

- **Try it first:** a new button on the welcome screen opens Solis next to the Windows taskbar without taking over any keys
- On a new install, the apps pinned to your Windows taskbar are already on the bar
- Calmer card colors in the panel, and no empty gap in the quick panel

### New in 1.0.5

- The bar no longer disappears for a moment when you right-click the desktop or refresh it

### New in 1.0.4

- A new install starts with the basics in place: Start, search, dynamic island, open windows, tray, quick panel and clock
- Pick your city right in the weather widget. Before, you had to find another card for it
- Fixed a widget breaking its row when a playing video or song had a line break in its title
- A widget you add settles straight into its place instead of flying in from the edge
- Quick settings and quick panel opened the same thing, so they are now one widget: quick panel
- The island is now called dynamic island in every language

### New in 1.0.3

- The headphone battery widget now also reads wireless headsets that use a USB receiver: SteelSeries Arctis, Logitech G, HyperX Cloud, Corsair and Sony INZONE models, next to Bluetooth ones. Tested on an Arctis Nova 5; the others follow the notes of the [HeadsetControl](https://github.com/Sapd/HeadsetControl) project, so please report a model that shows nothing
- Bluetooth LE Audio headphones are recognized as headphones

### New in 1.0.2

- Opening the panel uses about half the CPU it did. The accessibility tree is now built only while a screen reader, magnifier or voice control is running
- Single-color app icons such as ChatGPT now sit on a clean plate and stay sharp in light and dark themes

### New in 1.0.0

- First public release, under the GNU GPL v3.0
- 10 languages: English, Türkçe, Deutsch, Español, Français, Português, Русский, العربية, فارسی, 中文
- The bar appears about twice as fast at startup
- News in your own language (Deutsche Welle; TRT Haber in Turkish)

For Windows 11 (64-bit). Library notices: `THIRD-PARTY.txt`.
