<!-- org.byo.Rules | org.byo.Rules | firewall, network, connections, ports, firewalld, ufw, opensnitch, rules, security, permissions, protocol, profiles, allow, deny, block -->
# Firewall

Control what can connect to this computer, what apps connect to, and what apps may do to each other.

## Protect this computer on the network

Select Incoming Connections in the sidebar, and turn on *Firewall*. If no firewall is installed, you can install one there. Changes require an administrator password.

With ufw, choose *Show Rules* to see the rules that exist already.

## Allow a connection to this computer

1. Select Incoming Connections.
2. Choose *Allow Service or Port…*.
3. Enter the name of a service, such as `ssh`, or a port, such as `8080/tcp`.
4. Choose *Allow*.

If you manage this computer with SSH, keep the rule for SSH. Without it, you may no longer be able to connect.

## Control what apps connect to

This requires OpenSnitch, a separate program that you can install under App Connections. When an app connects to a new server, you are asked whether to allow it.

- App Connections shows what apps connected to. Select a connection, and choose *Always Allow* or *Always Deny* to change what happens from now on.
- App Rules shows your answers. You can turn them off or delete them there.

## See what was blocked between apps

Apps also need permission to do something to other apps, such as reading what you type. Select Activity to see what was blocked. To allow an action, select it, choose *Allow…*, and then choose *Add*. Press ⌘S to apply the change, and confirm it.

Most people never have to change these rules. Only allow what you understand. To change what an app may use, such as your calendars, open [Privacy and Security](byo-settings:privacy) instead.

## Add a rule for an app

1. Select the app in the sidebar, under Running or Not Running.
2. Press ⌘N.
3. Choose *Allow* or *Deny*, and an action, and choose *Add*.
4. Press ⌘S to apply your changes, and confirm them.

Rules higher in the list take precedence. You can turn off, move or delete your own rules. Those that come with the system can’t be changed, but your rules can override them.

To find out which rule decides about an action, select Test.

## On a Mac

Firewall shows the state of the built-in firewall of macOS. To change it, choose *Open System Settings…*. Connections of apps can’t be controlled.
