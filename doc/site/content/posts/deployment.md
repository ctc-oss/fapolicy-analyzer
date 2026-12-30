---
title: "Review a deployment and decide what to keep"
description: "Compare a proposed rule with the current policy, check the other pending changes and prepare for the 30-second rollback window."
date: 2026-12-30
series: "Deep dive"
topic: Deployment
cover: deploy-rules.png
weight: 12
---

The Analyzer asks two different questions during deployment. The first asks whether to apply the draft. The second asks whether to keep the result on the host. Knowing which question is on screen matters most when something looks wrong.

## Decide what success looks like

Suppose your [saved draft]({{< relref "posts/sessions.md" >}}) adds a denial for opens under `/tmp/denied/`. On an isolated test host, prepare two checks with the same program and user. Identify one file under that directory that should become inaccessible and one outside it that should stay readable. Verify the starting behavior first.

{{< note "Important" >}}
Have a separate way to recover the host before applying policy. You have 30 seconds to confirm after deployment. If you only want to review the draft, stop at the first dialog.
{{< /note >}}

## Inspect the whole change

Choose **Deploy** on the toolbar. If **Unsaved Changes** lists an editor, choose **Cancel** and save any text you need. Continuing can discard unsaved text.

{{< shot "deploy-confirm.png" "Deployment summary with Edit Rules, one addition and an optional pre-deployment archive" "The summary covers changes across the application. Choose Rule Details to inspect this one." >}}

Read every row under **Action** and **Change**. A resource restored to its original contents drops out of the plan. Look for any unexpected trust paths or destinations under `trust.d`. Open **Config Details** and **Filter Details** when those resources are included.

In **Rule Details**, read **Previous Rules** on the left and **New Rules** on the right. Compare the file headings and the position of the first matching rule. Moving a line can count as a removal and an addition even if its wording is unchanged.

{{< shot "deploy-rules.png" "Side-by-side comparison with a single new deny_audit line at the start of 10-site.rules" "The leading plus marks an addition. The new rule precedes the existing exceptions for the reporting directory." >}}

Enter a path in each search box and press **Enter** to find it in each version. Clear both searches and press **Enter** in each to check whether a broader rule would match earlier. Close the comparison and choose **No** in the summary to keep editing.

## Apply the reviewed draft

If you need an archive, select the archive checkbox before you choose **Yes**. Choose a `.tgz` filename for the current daemon data and configuration. Keep the proposed edits separately in a session file.

{{< note "Warning" >}}
Canceling the archive chooser skips the archive and deployment continues. Deployment can also continue if the archive cannot be written. If a verified backup is a prerequisite, arrange it before choosing **Yes**.
{{< /note >}}

The Analyzer checks for conflicting changes on disk and writes the affected resources. It restarts a running service. A stopped service stays stopped, so you cannot confirm enforcement from an access test in that state.

## Keep or roll back

{{< shot "deploy-keep.png" "Keep these changes prompt with 30 seconds remaining and No and Yes buttons" "The files have changed by this point. Choosing No requests a rollback." >}}

Run the two prepared checks immediately. Choose **Yes** to keep the result. **No** or an expired countdown requests a rollback. After a successful rollback the previous policy is back on disk and the edits remain available for correction.

If a notification says *Rules checked with the local grammar only*, the native rules check was unavailable. Verify the service state and the actual behavior before relying on the change.

If a check rejects the draft, capture the full error and any filename or line number. If recovery fails, record the reported recovery path, verify the [daemon state]({{< relref "posts/daemon.md" >}}) and establish which files are in effect before retrying.
