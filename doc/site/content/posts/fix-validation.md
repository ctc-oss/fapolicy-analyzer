---
title: "Fix a rule error when the line numbers disagree"
description: "Locate a typo reported as file line 4, editor line 12 and rule 5, then check whether the corrected rule can ever match."
date: 2026-12-30
series: "How-to"
topic: Rules
cover: rules-validation.png
weight: 6
---

A new rule for `/opt/demo/summary.csv` fails validation. The notification points to `90-default.rules:4`, **Status Information** says **rule 5**, and the typo appears on line 12. All three locations are correct.

## Locate the failing text

In **Tool > Rules**, choose **Rules Editor**. After an edit, select **Validate Rules** on the toolbar. Expand the syntax error under **Status Information** and read the filename and reason in the notification. The screenshot shows the floating message. Earlier builds put the same information in a banner above the editor.

{{< shot "rules-validation.png" "Validation reports an invalid permission in 90-default.rules while the editor shows perm=opne on line 12" "The file marker is on line 8. Count the four lines below it, starting with the comment." >}}

| Location | How to find it |
| --- | --- |
| File line 4 | Find `[90-default.rules]`. Count the comment as line 1 of that file and the two execution rules as lines 2 and 3. |
| Editor line 12 | Read the left margin of the combined document. The editor counts the markers too. |
| Rule 5 | Count the four earlier rules across both files. Skip comments, blank lines, file markers and the set definition. |

The message lists the permitted values for `perm`. For this open request, replace just `opne` with `open`. Choose **Validate Rules** again. The syntax error should clear. Expand any remaining warnings and check what each one refers to.

## Check whether the fix changes a decision

Switch to **Rules View** and clear any search. Read the two rules in `10-site.rules` before the corrected line in `90-default.rules`.

{{< shot "rules-viewer.png" "The original four rules with an allow and a directory denial above two execution rules" "These four rules were already present before the new line was added. Rule 2 catches every remaining open under /opt/demo/." >}}

Here the first rule already allows a trusted file opened by a member of `%readers`. The second denies every other open in the directory. Either way, evaluation stops before reaching the corrected fifth rule. Fixing the spelling alone leaves the original denial in effect.

{{< note "Warning" >}}
The new line uses `all` for the subject. Moving it above the directory denial could let every program open the report. Identify the intended program and trust requirements before considering an exception.
{{< /note >}}

{{< check "Would a successful syntax check prove the new rule works?" >}}
No. To test whether rule 5 can decide a request, try to name an open of `summary.csv` that gets past both the trusted-reader allowance and the following directory denial. In this policy every such request has already received a decision.
{{< /check >}}

## If the syntax count is zero

A policy can fail even when every individual rule parses. In a separate test on Rocky Linux 9 and 10, a duplicate definition of `%ids` produced zero rule syntax errors and a policy error on line 2 of `10-site.rules`. A set definition has no rule row to expand. Check the notification for a source location. If **Save Rules** offers to save a failed draft, choose **Cancel** and resolve the problem first.

Once the order and scope are correct, validate again and choose **Save Rules**. This stages the change. [Review the deployment]({{< relref "posts/deployment.md" >}}) separately. The host can still reject an account name that was valid syntax in the editor.
