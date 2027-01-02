<!-- org.byo.Preferences | preferences-system | preferences, options, account, family, people, groups, children, recovery, sync, server, help, administrator, configuration, network, bluetooth, sound, display, power, default apps -->
# Settings

Change how the computer looks and works.

## Find a setting

Press ⌘F, or select the search field, and type what you want to change, such as “wallpaper” or “monitor”. Apps and permissions have their own pages, which search finds, too.

Pages that belong together are in one place, such as Date and Time in General. A row with an arrow opens such a page. To go back, press ⌘[, use the button in the toolbar, or swipe right with two fingers. ⌘] goes forward again.

## Pages that you may need first

| Page | What you can change |
|---|---|
| [Account](byo-settings:account) | Your devices, how to recover your account, and what your devices share |
| [Network](byo-settings:network) | Wi-Fi and other connections |
| [Bluetooth](byo-settings:bluetooth) | Headphones, keyboards and other devices |
| [Sound](byo-settings:sound) | Speakers, microphones and their volume |
| [Display](byo-settings:display) | Resolution, scale and the arrangement of several screens |
| [Appearance](byo-settings:looks) | Theme, colors and the size of text |
| [Default Apps](byo-settings:apps) | Which app opens links, email and files |
| [Notifications](byo-settings:notifications) | Which apps can show notifications |
| [Privacy and Security](byo-settings:privacy) | What apps may use, such as your calendars |
| [Components](byo-settings:components) | Programs, dictionaries and voices that apps use: what is installed, how large it is, and removing it |

## Connect to a network

Open [Wi-Fi](byo-settings:wifi), and select a network. If yours isn’t listed because it’s hidden, choose *Join Other Network…*, and enter its name.

Cables need no setup. To add a VPN, open [Network](byo-settings:network), choose *Import…*, and select the WireGuard or OpenVPN file that you got from its provider.

## Set a network address yourself

Most networks give this computer an address. Only change this if whoever manages the network asks you to.

1. Open the details of the network that you’re connected to.
2. Next to *Configure IPv4*, choose *Manual*.
3. Enter the IP address, the subnet mask and the router. The mask can be `255.255.255.0` or only `24`.
4. Enter the DNS servers. Press Return or type a comma after each.
5. Choose *Apply*.

If you can’t connect any more after that, choose *Automatic (DHCP)* again.

## Set up an account

An account connects your devices, and you with the people you know. Select *Set Up Account* at the top, and choose one:

- **Cloud Account** works everywhere, and can be recovered if you lose all of your devices. Choose who provides it at the top right. The provider can’t read what your devices send.
- **Local Account** only exists on your devices, which find each other in the same network. You can choose a provider later.

After that, you can set up recovery, more devices, and a family. All of these can also wait.

## Add another device

1. On a device with your account, open [Account](byo-settings:account), and press *Add Device…*. It shows a code.
2. On the new one, select *Set Up Account*, press *Sign In…*, choose *Another Device*, and enter the code. If the new device is shown below the code, you can also press *Connect* there.
3. Confirm on both. Choose what the other device can do without asking. You can change that later.

## Decide what a device may do

Open [Account](byo-settings:account), and select the device. The switches are for what it can do without asking. *More…* has everything, with a menu for each thing:

- *Always* allows it without asking.
- *Ask* asks you each time.
- *Never* doesn’t allow it.

What you choose for one device counts more than what you choose for all of yours.

If a device should ask first, someone has to be there to answer. To control it when nobody is, choose *Always* on that device. You can also set a passphrase in [Sign-In and Recovery](byo-settings:recovery). Even someone who gets a device into your account can’t control the others without it.

## Replace a device

Add the new device first. On it, open [Account](byo-settings:account), select the new device, and press *Replace…*. It gets the folders and backups of the old one, which is removed.

## If you have lost a device

On another one, open [Account](byo-settings:account), select the lost one, and press *Lost Device…*. You can let it ring, lock it with a message, or sign it out. If it isn’t online, that is done as soon as it is.

Only do this with a device that you have in front of you. If someone asks you to enter or send a code, don’t.

## Choose what your devices share

Open [Shared Between My Devices](byo-settings:together). To have the same settings and themes as on another device, choose it in *Settings and themes*. The settings from before are kept for 30 days.

To stop all sharing with one device for a while, turn on *Pause sharing with this device* there. It appears offline to all others, which can still share with each other.

## Be prepared to lose all devices

If you have another device, it can add a new one. If you lose all of them, you can only get back in if you use a server, and have set up one of these in [Sign-In and Recovery](byo-settings:recovery):

- **Trusted people** confirm that it’s you. They can’t see your files, or use your account. Two of them together, or one and whoever runs your server, could take it over while all of your devices are off, so choose people that you trust.
- **An email address and a password**, if your server offers that. Whoever runs the server could try to guess the password, so choose a long one that you don’t use anywhere else.
- **A Recovery Kit** is a page with a code. Print or save it, and keep it in a safe place. Anyone who has it can take over your account.

Changes to these count after a day. Until then, any of your devices can refuse them.

With a server, you also choose how long a new device has to wait after recovery. In that time, your other devices can refuse it. A shorter time only counts once the old one is over.

## Recover your account

On a new device, open [Account](byo-settings:account), press *Sign In…*, and choose a way. If a trusted person helps you, call or meet them. They can see the addresses that you need under *People and Groups* in Settings, and then need the digits that you see. With a Recovery Kit, open the file, scan the code on the page with a camera, or enter the words and the server.

Devices that you still have don’t share anything with the new one until you confirm it on each of them. If one of them says that a new device wants to use your account and it isn’t yours, press *Refuse…*.

If you can’t recover it, set up a new account. Files on your devices don’t need the old one, but what is only stored encrypted elsewhere is lost.

## Reach your devices everywhere

Without a server, devices only find each other in the same network. To use one, open [Sign-In and Recovery](byo-settings:recovery).

A server sees the network addresses of your devices, which of them connect, when, and how much they send. It can’t read what they send, or add a device to your account.

The same page has a passphrase for remote access. Even someone who gets a device into your account can’t control the others without it. It is never sent to a server.

## Add a person

Open [People and Groups](byo-settings:people), and give the code only to this person. They enter it on the same page of their device. Then choose what they may do.

To make sure that it’s really them, compare the numbers on their page while you are in the same room, or in a call. Do that again if their account was recovered, as it could be somebody else.

A list is only for you, and decides what the people in it may do. Everyone in a shared group sees the same members.

## Set up a family

Open [Family](byo-settings:family), and invite someone as an adult or a child. Nobody is in the family before they have accepted.

- *Organizers* invite and remove people, and change roles. Make a second adult an organizer, so that someone can still do that if you lose your account.
- *Adults* decide for themselves, and help to decide for children.
- For *children*, adults decide what they can do without asking. The child can see all of that.

What the others can do on your devices is still up to you. Someone who can reinstall a device can get around the rules for children.

## Get help from someone

Open [Help and Management](byo-settings:management), and choose a person, or tell a code to the person who helps you. They only see your screen. If they want to control it, you’re asked again.

If they need to make administrator changes, you’re asked, and enter your password yourself. Never tell it to anyone. Nobody from a bank, a store, or a software company calls to ask for any of this.

## Let someone manage this device

Someone who manages a device can change settings, install apps, and restart it, also when nobody is there. That is for your own servers, the computer of a relative, or those of a team.

At the device, open [Help and Management](byo-settings:management). This isn’t possible from another device. The page also shows what administrators did.

## Make everything larger or smaller

Open [Display](byo-settings:display) and drag the Scale slider. The recommended scale has a mark: 200% on a high-resolution display, and 100% on others. Below the percentage is how much space that leaves.

To make only text larger, use Text size in [Appearance](byo-settings:looks).

## See labels in a second language

If you are learning a language, labels can be in that one, too.

1. Open [Language and Region](byo-settings:region).
2. Choose a language for Second language.
3. Below Second Language, choose how large it is for window titles, buttons, menus and so on, or Off for those that you don’t want it for.

With Based on theme, only some themes have one. Only the labels of apps that come with the system can be shown like this.

## Use a vertical layout

Mongolian in its own script is written from top to bottom. Apps can be laid out for that, with any language. This is a beta, so some things may look wrong.

1. Open [Language and Region](byo-settings:region).
2. Choose On for Vertical layout (Beta).

Sidebars then have their items next to each other, and the rest of a window scrolls to the side. With Based on language, only languages such as Mongolian have this. If something doesn’t look or work as you expect, tell us with Feedback Assistant.

## Make text easier to read

In [Appearance](byo-settings:looks), under Accessibility, Sample shows what your text looks like while you change it.

- If letters look faint, increase Text contrast. If they look too heavy, decrease it. The line shows the usual value.
- On an LCD with large pixels, choose Sharper on LCDs for Smooth text. Letters then use the red, green and blue strips of the display. If they get worse, try Sharper on LCDs (blue first).
- If letters have colored edges then, decrease Text sharpness.
- To have letters made of whole pixels, choose Never, or Only large text.

Sharper on LCDs has no effect with larger pixels, few colors or a turned display.

## Change the resolution

If BYO/OS runs right on the computer and not in a window or with a graphics card of its own, [Display](byo-settings:display) also has Resolution and Colors. The first resolution in the menu is the best one for your display. After choosing another one, choose Keep within 15 seconds. If you can’t see anything, wait, and the previous one comes back.

Fewer colors are for old computers. What is in between is made of small dots then.

## Choose how everything is drawn

Everything is drawn by your graphics card if there is one. In [Display](byo-settings:display), Rendering lets the processor do it instead, for example if the graphics card has problems. “Software, without Transparency” and the ones below it are faster on slow computers.

With Limit Colors, everything has only as many colors as old computers had, or is black and white. Both change at once, and nothing has to be restarted.

With E-Ink Colors, everything is made of a few inks, as on colored electronic paper. Under Ink colors, click one to choose another color, and use Add and Remove for how many there are, from 2 to 16.

With a larger Pixel Size, each pixel is a square of 2 × 2, 3 × 3 or 4 × 4 of the display. That looks like an old display, and is faster on a slow computer with a large one. Everything also gets larger, unless the display has very small pixels. If little would fit on the display then, the recommended scale is a bit smaller.

## See videos in high dynamic range

If your display can show it, [Display](byo-settings:display) has High dynamic range. With Automatic, it is on while there is a video or picture that has it. Its bright parts are brighter than white then, and everything else stays as it is.

It uses more energy. If you don’t see a difference, turn the brightness down a bit, so that the display has something left.

## Undo a change

Press ⌘Z, or choose Undo in the Edit menu, which says what was changed. ⇧⌘Z does it again. You can undo several changes, one after the other. A theme and the settings that you matched to it are one change.

If something else has changed a setting in the meantime, it stays as it is. Connections, passwords, permissions and disks can’t be undone.

## Settings of an app

Press ⌘, in the app. Or open [Apps](byo-settings:programs), select the app, and choose Settings….

## Find what you have installed

Open [Components](byo-settings:components). It lists the programs, dictionaries, voices and speech models that apps use, with their size. To remove one, press its button. Below are those that you can still install.

Apps that need something, and pages such as [Spelling](byo-settings:spelling) and [Spoken Text](byo-settings:speech), have a button for it: Manage Components….

## What an app may do

Open [Apps](byo-settings:programs) and select an app. Its page shows the permissions that it has asked for, and what it’s the default app for. You can change both.

To see all apps that may do something, such as use your contacts, open [Privacy and Security](byo-settings:privacy) and select the permission.

## Advanced settings

Config Editor shows every setting, including those that aren’t on any page. To open it, press its button in [About](byo-settings:about).
