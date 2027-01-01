<!-- 6 | sf:hand.raised.fill fd:preferences-system-privacy | permissions, security, sandbox, lock, passwords, allow, internet -->
# Privacy and permissions

Decide what apps can use, and lock the screen when you are away.

## What apps have to ask for

Apps that aren’t part of BYO/OS ask before they use your calendars, contacts, mail or passwords, record the screen, or control other apps. To change an answer, open [Privacy and Security](byo-settings:privacy), select the permission, and turn it on or off for the app. The page of an app in [Apps](byo-settings:programs) has all of its permissions.

## Apps in a sandbox

An app in a sandbox can’t access your files or the internet unless you allow it. To see which apps have one, open [Privacy and Security](byo-settings:privacy) and select Sandboxes.

## What goes over the internet

Weather and the search in Maps ask before they send anything for the first time, and say what is sent to whom. So does Stocks for each source of prices, such as Alpha Vantage and CoinGecko, and Podcasts before it searches for podcasts or free audiobooks. Reader only asks the websites whose feeds you add. Writing tools are off until you choose a provider in [Writing Tools](byo-settings:writing). Translate uses the same provider.

Dictation turns what you say into text on this computer, unless you choose an online service in [Dictation](byo-settings:dictation). It asks you before the first recording is sent, and while it listens, its panel shows who gets the recordings.

## See when a camera is on

A green dot at the top of the screen means that an app of BYO/OS uses a camera. Other apps may not show it.

## Lock the screen

Press ⌃⌘Q. To choose when the screen locks by itself, open [Lock Screen](byo-settings:lock). [Passwords](help:keyring) locks together with the screen.

## Unlock without your password

Open [Lock Screen](byo-settings:lock), and set up one or more of these. You need your password for that, and it always works, too.

- **PIN:** 4 to 16 digits.
- **Pattern:** a line that connects at least 4 of 9 dots. Others can easily see it while you draw it.
- **Fingerprint:** if your computer has a fingerprint reader that Linux supports.
- **Security key:** such as a YubiKey. Connect it, and touch it once it blinks. Whoever has the key can unlock the screen.
- **Face recognition:** with the camera of your computer. This is the least safe one: a good photo of you, or someone who looks like you, may unlock the screen.

After 5 wrong attempts, only your password works. To log in after a restart, you always need your password.
