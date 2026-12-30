---
title: "Read the cache charts across a counter reset"
description: "Measure hits and misses over one workload and learn why occupied slots can keep rising after the counters restart."
date: 2026-12-30
series: "Deep dive"
topic: Cache
cover: cache-view.png
weight: 13
---

In the space of a minute, the object hit count goes from 2,350 to 982 while the number of occupied object slots rises from 1,234 to 1,542. Did the daemon lose its cache? The two charts measure different things. A reset can restart the count of lookups while the cache still holds entries.

## Establish the time window

Open **Daemon > Cache Stats** and check **State** and **Metrics** at the top left. The Analyzer follows `fapolicyd.state` and `fapolicyd.metrics` under `/run/fapolicyd/`. The timestamps show when each file was modified and can advance independently. On systems with a combined report, both can come from the state file. The Analyzer also recognizes the older `/run/fapolicyd.state` path.

{{< note "Note" >}}
A disabled menu item indicates a build without the optional statistics feature. The project’s Fedora and Enterprise Linux RPM specifications currently omit this feature. The examples use a build with statistics enabled and sample reports. If the page opens but reports are unavailable, check report settings and read permissions. A dash or a gap in a line indicates missing data. Only count a zero when the report actually supplies one.
{{< /note >}}

{{< shot "cache-view.png" "Two workers with separate object and subject capacity totals and four charts of sample cache data" "The sample report ends at 10:41:40. Both timestamps agree, so the final occupancy and lookup counts cover the same endpoint." >}}

## Match the chart to the question

- **Object Cache** tracks hits and misses for accessed files. **Subject Cache** measures them for requesting processes. A miss means the lookup found no reusable entry. To investigate a denial, use the [event viewer]({{< relref "posts/events.md" >}}).
- **Slots Used** tracks occupancy. Divide by total capacity. Here two workers with 8,191 object slots each give 16,382 slots. The 1,234 occupied slots use about 7.5% of that capacity.
- **Cache Evictions** counts entries removed from the caches. Look at the counts as well as the percentages. The example shows 12 object evictions even though the displayed percentage rounds to zero.

## Calculate the hit rate for one run

Read the summary at the start and end of a repeatable workload. Keep the page open and record both readings. The charts show a rolling history of about five minutes. Here are the object counters behind the first example.

| Reading | Hits | Misses |
| --- | ---: | ---: |
| Start | 640 | 310 |
| End | 2,350 | 904 |
| Increase | 1,710 | 594 |

Divide the additional hits by all additional lookups. The workload had 1,710 hits out of 2,304 lookups, or about **74.2%**. Repeat with the same workload. A rise in misses alongside more evictions and high occupancy is a reason to investigate capacity. A first pass over many new files can also produce misses.

{{< cache-rate >}}

## Start fresh at a dashed line

{{< shot "cache-reset.png" "Dashed lines break the hit, miss and eviction curves while Slots Used continues rising" "This example simulates a metrics reset at 10:41:50. Read each side of the dashed line separately." >}}

The Analyzer can detect a daemon restart, a change in **Last metrics reset**, or a drop in a hit, miss or eviction counter. A drop in occupied slots alone does not mark a reset. Start another measurement with two readings on the same side of that boundary. Subtracting 2,350 from 982 across it would produce a meaningless negative count.

{{< note "Important" >}}
**Flush Cache** requests an object cache flush from the running daemon. It is a live action. The notification confirms submission only. If a flush was intended, check subsequent state reports for its effect.
{{< /note >}}
