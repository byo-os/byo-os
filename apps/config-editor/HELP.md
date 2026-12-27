<!-- org.byo.ConfigEditor | org.byo.ConfigEditor | settings, registry, defaults, preferences, config, toml -->
# Config Editor

View and change the settings of all apps, including those that aren’t in [Settings](help:preferences).

Some settings aren’t meant to be changed by hand. If an app stops working after a change, press ⌘Z to undo the change, or remove the key.

## Find a setting

Settings are grouped in domains. A domain usually belongs to one app or one part of the desktop. Select a domain in the sidebar to see its keys.

- Press ⌘F to search all settings. Press F3 for the next result.
- Press ⌘L to go to an address, such as `appearance.accent`.
- Press ⇧⌘H to show only settings that you have changed.

Select a key to see what it does, and its default value.

## Change a setting

Double-click the key, enter the value, and choose *Save*. Keys that can only be on or off change when you double-click them.

To go back to the default, select the key, and choose *Restore Default*. For a whole domain, choose *Edit › Restore Defaults for Domain*.

## Add or remove a key

1. Select a domain.
2. Choose a type in *Edit › New*, such as *Text…* or *Number…*.
3. Enter a name and a value, and choose *Create*.

To rename a key that you added, press F2. To remove it, press ⌘⌫. To add a domain, press ⇧⌘N.

## Copy settings to another computer

1. Select the domain, and press ⇧⌘S to export it.
2. On the other computer, press ⌘O, and select the file.

If the domain already has settings there, choose *Replace* to replace all of them, or *Add* to add only the keys from the file.

## Use a setting in a terminal or script

Select the key, and press ⇧⌘C. This copies a command that sets the key to its current value.

## Correct a file with an error

Settings are stored in text files, which you can also edit yourself: press ⌘E. If a file contains an error, the previous settings are used until you correct the file. Choose *Open File* to do that.
