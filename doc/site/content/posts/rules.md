---
title: "Read a policy in evaluation order"
description: "Follow a rule number back to its source file and see how a file rename can change an access decision."
date: 2026-12-30
series: "Deep dive"
topic: Rules
cover: rules-viewer.png
weight: 2
---

An event in the [sample investigation]({{< relref "posts/investigate-denial.md" >}}) names rule 2. You open **Tool > Rules**, look at line 2 and find a comment. Where did the denial come from?

Opening the downloaded log leaves your local rules unchanged. The screenshots use a small example policy. Rule 2 on your host may be completely different.

The two tabs show the same policy from different angles. **Rules View** numbers the decisions in evaluation order. **Rules Editor** shows the source text that produced them, including comments, blank lines and named sets. Start with the number, then read the surrounding text.

## Find the decision

1. Switch to **Rules View**. Expand the file headings if necessary.
2. Enter `/opt/demo/` in the search box and press **Enter**. In this example two rows match. The count includes the matching rules only. File headings and the diagnostic messages under a rule don’t add to it.
3. Clear the search and press **Enter** again. Read from the first rule down. An earlier rule can match a broader path or all files and disappear from a search for this specific directory.

{{< shot "rules-viewer.png" "Four numbered rules grouped under 10-site.rules and 90-default.rules" "Rules 1 and 2 cover opens under /opt/demo/. The two execution rules come later." >}}

{{< note "Important" >}}
Rule numbers belong to a particular version of the policy. Inserting one rule at the top renumbers every rule below it. If an older event has no verified link to this policy, treat a matching number as a lead. Check the policy in use when the event occurred.
{{< /note >}}

## Read the rule that came first

Switch to **Rules Editor**. Follow `%readers` from the first allow rule back to its definition. It contains `/usr/bin/cat` and `/usr/bin/head`. To the left of the colon the rule checks the program opening the file. To the right it checks the directory and requires a trusted object.

{{< shot "rules-editor.png" "The readers set on editor line 3 and two rules for the demo directory on lines 5 and 6" "Rule 2 appears on editor line 6. Its scope becomes clear when you read the allow rule above it." >}}

To test the reasoning, consider two opens by `head` under the policy shown here. With a trusted object in that directory, rule 1 matches and evaluation stops. With an untrusted object, rule 1 fails the trust check. Rule 2 then denies the open and requests an audit record. Moving that denial ahead of the exception would deny both opens.

## Split a file without changing the outcome

In a policy built from `rules.d`, a marker such as `[10-site.rules]` assigns the following text to a file. The Analyzer strips these markers when it writes the files.

To separate the directory denial, put `[20-reports.rules]` on its own line immediately above that rule. Think through what a rename would do. If you named this file `05-reports.rules`, the denial would sort ahead of `10-site.rules` and block even the trusted readers. To merge the sections again, remove just the new marker. Leave the rule itself in place.

{{< note "Tip" >}}
Use a unique filename ending in `.rules`. The Analyzer sorts fragments by filename using version order, so `2-site.rules` comes before `10-site.rules`. Text ahead of the first marker goes into `00-analyzer.rules`. Keep a single-file policy in one section.
{{< /note >}}

Choose **Validate Rules** to refresh the preview after an edit. Check that the set still precedes its use and that the exception still precedes the denial. **Save Rules** stages the draft. You can now [compare the two policies]({{< relref "posts/deployment.md" >}}) before deciding whether to apply it.
