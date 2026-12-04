# 0502. Timeline holdings, bands and navigation

How timeline holdings are described at recorded reads, how lane bands are drawn at pixel resolution, and how the clipped timeline is painted and navigated.

## Describe timeline holdings at the recorded read

A recorded run covers the whole last hour. A lost interval visibly breaks a bar or line, and its holder remains unknown during that interval. A run can continue across an unrecorded stretch without asserting the holding ended. Join its state wording only when every intervening hour was unobserved and the caller's identity or relation rule agrees. Once another read shows the holding gone, report an end by that read, since the exact end may be somewhere in the gap. Likewise, a holding present after a branch starts or a gap ends can be described as held by that time. Keep native sorted histories linear and use a streaming coverage cursor to handle one long missing span crossing several gaps.

Changing the visible extent during live playback does not move a user's zoom or pan. The final hour's right edge can be drawn as geometry while its label stays attached to the actual read. Point markers do not act as holders. A span's completion mark stays at the reached end, and a live-cut span can leave its trailing edge open within recorded hours. A missing count draws nothing, and a known zero remains represented in the values. If a closed icon-only lane lacks its art, use the holder name to keep it identifiable. A lane configured without art and labels can remain plain.

Stable row IDs bind holders and sub-rows independently of dated names or pictures. A one-entity lane can keep its label when the holder state changes, and its dated art or label can cross-fade under the same identity. Share one vertical value scale across bands and avoid expanding large histories into argument lists. Compute nonoverlapping command sub-rows by inclusive end hour, then reuse those row positions for drawing, pointer resolution and keyboard reveal.

[Recorded state](../../ui/src/charts/timeline/runState.ts) · Extent · [Lane and holder layout](../../ui/src/charts/timeline/layout.ts) · Bar labels

## Preserve recorded lane bands when drawing at pixel resolution

Map recorded steps to whole pixel columns. A fully covered column shows the thickest step that reaches it and keeps that step's span and hour. Leave a column touching an unrecorded gap empty. Its peak can carry to the nearest drawn column within the same span. A step clipped only by the plot edge can still draw. Adjacent steps that stay covered across a holder change can meet without introducing a data gap.

If a span would receive no column at all, try the midpoint column it touches and then its other columns in distance order. It can occupy a free column or displace a thinner mark, which then tries its remaining columns. Full-coverage columns stay assigned. Where possible, shift thin marks away from an unrecorded gap wider than a pixel. Resolve neighbors in both directions so a mark pinned at a plot edge can leave the movement to its neighbor. Use indexed queues and arrays, and a sweep over steps and plot columns, to keep many small bands affordable. A recorded zero can still have the minimum visible thickness.

A plain bar narrower than a pixel keeps a full column inside the plot if any of its hours are visible. Hit testing uses the rectangles in reverse draw order. Band hits use the span and step assigned to the drawn column. Clamp the described hour to that step when a short band moved outside its own hours, so hover and Jump to agree. A band layout is reused while its lane and view identity are unchanged. Off-screen and removed lanes drop from this cache.

Keyboard stops include the actual draws, step changes and supplied read hours that keep the same bar. A zoom starting in a partial hour can reach the held value there, even when it is the span's last hour. Floor the described hour as pointer hover does. Skip stops outside the visible range, outside reached hours or in gaps in a band. Use a linear walk to match ordered stops and steps. A stable stop ID lets keyboard focus follow the selected observation as the view changes.

[Timeline geometry](../../ui/src/charts/timeline/layout.ts) · Band behavior tests

## Paint and navigate the clipped timeline in full-lane coordinates

A full-height spacer represents all lanes. The canvas covers the clipped viewport and overscan while retaining full-timeline layout-pixel coordinates. The parent keeps ownership of scrolling. A large scroll jump paints from the scroll event, before the next frame. Layout measurements run on scrolling, resize and lane changes, so playback frames do not force layout. Read the placed viewport before updating backing dimensions, since resizing clears canvas state. Capture the elements used by observers and cleanup because React can clear their refs before an unmount cleanup. Cache label metrics by font, text and width.

Keep a stable campaign label catalogue so expanding lanes and changing playback rows do not continually refit the left column. Requests for sorted lane names can cover the full catalogue. Flags and visible-lane reads cover what the viewport shows and its margin. The reported view excludes sticky axes and rendering overscan. Rate-limit whole-hour summary requests as the view changes, report its newest range when it settles, and detect a new lane selection even when its count matches.

Pointer and keyboard tooltips resolve the same drawn bar or band. In the left column, describe the holder at the playhead. A keyboard lane is retained by identity through insertion and removal, and a stop retained by identity through zoom. If no stop remains in view, describe that lane's held state at a reached hour in view. Report nothing before playback reaches the view. Scrolling to a selected lane accounts for widget zoom and a sticky axis. Read the full tooltip to assistive technology while requesting rich art only for visible rows. Hold a keyboard tooltip until the pointer moves; do not steal the shared tooltip after another chart takes it. Leave it dismissed on Escape until the pointer moves again.

Timeline component · Viewport sizing · Lane requests
