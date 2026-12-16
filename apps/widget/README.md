# 626 Labs Remote (Android widget)

The source of the Home Screen widget "626 Labs Remote". It is a Claude widget: the live copy is a private Claude artifact, and the Claude app on Android runs it. Nothing here is compiled or shipped with the Agent.

## What it does

- `load()` calls `machine_feed` on the 626Labs Dash connector every 15 minutes. It shows each machine, Online or Offline, and its newest request with the status.
- Each online machine has one button. It calls `propose_on_machine` with the machine's id and the recipe `status`.
- The person approves each run at the machine, in the approval bar, unless a timed approval there already covers it. The widget has no control that approves, denies or confirms a request. Do not add one.

Each machine needs a recipe named `status` (Agent tray, Recipes). Without it the Agent refuses the request.

## Known limit

After a tap the plate says "Sent. Approve on <machine>." until the next load, also when the machine refused at once.

## To change it

1. Edit `widget.js` and `widget.json` with the `android-widget-builder` skill in Claude. Run its `check.mjs` until it passes.
2. Publish a new version of the same artifact.
3. Commit the same two files here. They must match the live version byte for byte.

Put no machine id, key or real feed data in these files. The check needs a sample reply (`replies.json`): keep it out of this repo.
