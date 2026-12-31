# Incidents and maintenance

## Incidents

An incident is the story of a problem: what happened, who is affected, and what you do about it.

**nadi opens one by itself** when a monitor goes down, and resolves it when the monitor is back. These are
internal, so only your team sees them. You can turn this off under **Settings → General**.

**You write one** with **Report incident**, when there is something to say:

<p align="center">
  <img src="../assets/incident.gif" alt="An incident is written, appears on the status page with its full report one click away, and is resolved with an update." width="820">
</p>

| Field | |
| --- | --- |
| Status | Investigating, identified, monitoring or resolved |
| Severity | Minor, major or critical. A critical public one shows as a partial outage on the status page |
| Report | Markdown. **Preview** shows how it will look |
| Who can see it | **Internal**: your team. **Public**: also your status pages |
| Affected monitors | Decides on which status pages it appears. None means on all of them |
| Tags | To find it later. Only your team sees them |
| Notify now | Tells your channels, and the subscribers if it's public |

Then **post updates** until it's resolved. **Acknowledge** tells your team that someone is on it.

Find old ones by text, tag, state or date. **Share** makes a link to one incident, also to an internal one,
for someone without an account. Turn sharing off, and the link stops working.

## Maintenance

Plan work before it happens. During the time you choose:

- The monitors show **maintenance** instead of down
- Nobody is alerted about them
- The status page announces it before, and shows it while it runs

Subscribers and channels hear when it's planned, when it starts and when it ends, if **Send notifications** is on.
Finished early? Press **End now**, and the normal checks count again.
