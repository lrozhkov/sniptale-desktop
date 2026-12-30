# ADR 0009. Render job control messages

Desktop implements the control parser and refusal path for the first draft of `render-jobs-v1`. This decision covers discovery and command admission. It leaves offline execution disabled.

## Compatibility

Keep Native Messaging v2 and the existing settings and receipt requirements. An extension can add `render-jobs-v1` to its hello. Desktop must omit `capabilities.renderJobs` unless both peers support the protocol and Desktop has verified an offline export profile. The recording encoder alone cannot establish that capability. The absence of an offer leaves the existing capture workflow available.

The [shared examples](../../../contracts/native/fixtures/render-jobs-v1.json) cover positive exchanges and invalid inputs. The contract registry checks them against the shared schema. Keep this copy in sync with the extension. The examples include synthetic tickets and digests. They grant no authority.

## Ownership

The `protocol` owner checks closed message shapes, versions, bounds and identifiers. Render controls have a separate JSON budget of 900 KiB within the v2 frame limit. Render plans use a rational frame rate. Recording messages retain their integer frame rate.

The `app` owner associates the request with the current hello and browser registration. [IPC authorization](../../security/ipc-auth.md) defines the refusal rules. No command in this revision creates a job, opens a port, retains a source or publishes a result. The application cannot resume an export or acknowledge a recording through these messages.

## Conditions for execution

A later decision must assign ownership of offline work, protected storage, cancellation and recovery. Keep the resident lifecycle in [ADR 0001](0001-resident-media-worker-ownership.md) and the presentation boundary in [ADR 0008](0008-tauri-presentation-boundary.md).

Before admission, verify the exact composition build, source inventory, recipe version and preset version. A job must pin the immutable snapshot and every referenced resource through completion or cancellation. Reject an unsupported operation before accepting project data. Require a separate grant for each transfer. Keep the final copy until the authorized recipient confirms durable publication for that job.

Proof must cover the installed pair, timing, color, audio, resource limits and recovery. A local encoder experiment cannot authorize a production profile.
