# 626 machine feed (the "eyes" page)

A private Claude artifact page. It shows each enrolled machine, Online or Offline, and the last 20 requests sent to it, with the status and the answer. Nothing here is compiled or shipped with the Agent.

## What it does

- It calls one tool, `machine_feed`, on the 626Labs Dash connector. It reads again every 60 seconds while the page is open, and when you press Refresh.
- It is read only. It has no control that sends, approves or denies a request. Do not add one.
- Under 600 px wide it is one column. From 600 px (an open fold) it is a machine list and a detail pane.
- When a request has a `result` (a recipe that opted in), it shows the exit code and the last lines of output. Without one it shows nothing extra.
- Every value from the feed is set with `textContent`, never as HTML.

## To change it

1. Edit `index.html`.
2. Run `node apps/eyes/fixture.mjs <an empty folder>`. It writes pages with a made-up feed. Open `sheet.html` and look at 380 px and 720 px. The title of `ok.html` must read `injected=0 wide=false`.
3. Publish a new version of the same artifact. Its declaration must name `machine_feed` only.
4. Commit the same file here. It must match the live version byte for byte.

Put no machine id, key or real feed data in these files.
