---
title: Events
description: How apps hear about input, and how they answer.
---
An event begins with `!`, and has a kind, a number, and the object that it is for:

```byo
!press 4 save seat=compositor:seat
!change 2 wifi checked=true
!keydown 17 canvas key=z code=KeyZ mod-meta
```

## Ask for what you need

Controls tell you what matters by themselves, such as `!press` of a button. A `view` of your own only gets what it asks for:

```byo
+view canvas events="pointerdown,pointermove,pointerup,keydown" focusable
```

## Answer

```byo
!ack keydown 17 handled=true
```

Numbers count separately for each kind. `handled=false` means “not for me”: the event then goes on to what the object is in, as in a browser. With `capture`, an outer object hears of it first.

## The focus

Keys go to the object with the focus. An object can have it if it is `focusable`, and you can give it with `.focus canvas`.

The focus belongs to a **seat**, which is a person with a keyboard and a pointer. There can be several, and each has their own. If you send something in response to an event, pass its `seat` on.

Don’t use `keydown` for text. Input methods, on-screen keyboards, dictation and emoji all arrive as `textinput`. Better still, use a `text-field`, which has selections, undo and spelling already.

## Windows

`!configure` says how large a window should be. Answer with the new size and the new content in one batch, so that both change together. `!close` asks you to close it. See [Windows](/developers/reference/windows/).

## Requests and messages

Besides events, there are requests, which expect an answer, and messages, which don’t:

```byo
?measure 0 card               ask how large something is
.measure 0 x=12 y=40 width=320 height=88
.scroll-to list index=40      tell an object to do something
```

[Input and focus](/developers/reference/input/) has every event and its props.
