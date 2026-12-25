#!/usr/bin/env python3
"""An app with some text fields. It doesn't know that there are input methods."""

from byo import ack, commands, quote, send

send(
    """+view root class="flex flex-col gap-4 p-8 w-full h-full bg-zinc-950" {
        +text title content="Text fields" class="text-2xl text-white"
        +view form class="flex flex-col gap-3 w-[480px]" {
            +text-field name autofocus placeholder="Name"
            +text-field message default-value="Hold a key, or type ' and e"
            +text-field secret placeholder="Password" purpose=password
        }
        +text status content="" class="text-sm text-zinc-400"
    }""",
)

for command in commands():
    if command.op != "!" or command.kind == "ack":
        continue
    if command.kind in ("input", "change"):
        value = "•" * len(command["value"]) if command.target == "secret" else command["value"]
        status = f"{command.kind} {command.target}: {value}"
        send(f"@text status content={quote(status)}")
    ack(command)
