---
title: "Save a policy draft and pick it up later"
description: "Keep proposed changes in a session file, reopen them for review and recover staged work after an interruption."
date: 2026-12-30
series: "How-to"
topic: Sessions
cover: session-restored.png
weight: 9
---

You’ve added a denial for `/tmp/denied/` and want a colleague to review it tomorrow. The host should keep running its current policy overnight. Save the rule in the editor, then save the session to a file. Each step preserves a different part of your work.

## Read the two asterisks

- **Rules Editor \*** means text has changed in the editor. Validate the edit and choose **Save Rules** to stage it. For other editors use **Save Config** or **Save Filter** before changing pages.
- **An asterisk in the window title** means the Analyzer has pending changes. You can switch tools and build a draft that spans rules, configuration, trust filters and individual trust entries.

Both marks can appear together. For instance, you might stage a denial, then start revising its directory. Until you save the new text in the editor, a session save can capture the earlier directory.

## Give the draft a name

{{< shot "session-save.png" "Session menu with Save As selected above the Rules Editor" "Use the Session menu after saving the editor text." >}}

Choose **Session > Save As** and enter `review-rules.json`. Include the extension so the default file filter can find it later.

{{< shot "session-picker-save.png" "The Save As dialog with review-rules.json entered in Documents" "Choose a location accessible to the account that will reopen the draft." >}}

**Session > Save** updates the current session file. It asks for a filename the first time if there is no current file. Use **Save As** again before you try a different approach so the first version stays available.

{{< note "Tip" >}}
Keep the event log alongside your review notes. A session records the sequence of staged changes. It leaves the original log, the daemon’s running state and your current selection out of the file.
{{< /note >}}

## Reopen it without mixing drafts

Start the Analyzer with a clean draft if you want to inspect the file on its own. **Session > Open** applies the saved edits on top of any changes already staged. Opening another draft can combine work from both files.

{{< shot "session-picker-open.png" "The Open dialog with review-rules.json selected and FA Session files as the active filter" "If a saved file is missing, switch from FA Session files to Any files and check its extension." >}}

Choose **Open**, then look for the specific change you expected. Here the denial is the first rule under `[10-site.rules]`. Check the nearby rules too, particularly if someone else has edited the host policy since you saved the file.

{{< shot "session-restored.png" "Reopened Rules Editor with the denial for /tmp/denied/ on line 5" "The draft contains the proposed denial. Opening the file has left the running policy alone." >}}

For a second check, open the [deployment comparison]({{< relref "posts/deployment.md" >}}) and choose **No** in the summary to return to your draft.

{{< note "Important" >}}
A saved trust addition records the path and any chosen destination. When you reopen it, the Analyzer reads the file at that path and calculates its digest again. Verify the contents and source again, especially if someone replaced the file or you reopened the draft on another host.
{{< /note >}}

## Recover after an interruption

{{< shot "session-prerestore.png" "Open is available in the Session menu while Restore is disabled" "Open reads a file you select. Restore becomes available when the Analyzer detects a temporary recovery file at startup." >}}

The standard desktop launcher leaves autosave off. Save a session file for work you need to keep. When autosave is enabled, the Analyzer keeps temporary copies as staged changes evolve. The default is two copies. If **Prior Session Detected** appears on startup, choose **Yes** to attempt recovery. Choosing **No** leaves **Session > Restore** available during that run.

Check the recovered edits immediately and use **Session > Save As** for a permanent copy. Normal shutdown removes temporary recovery files.
