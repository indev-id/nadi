# MCP

nadi has a built-in server for the [Model Context Protocol](https://modelcontextprotocol.io). Connect Claude or
another assistant, and ask:

- What is down right now, and since when?
- Which monitors were slow this week?
- Open an incident for the checkout, and tell our customers that we're on it
- Schedule maintenance for the database tonight from 22:00 to 23:00

## Connect

1. Create a token under **Settings → API and MCP**. That page also shows these commands with your address.
2. Add nadi to your assistant. For Claude Code:

   ```bash
   claude mcp add --transport http nadi https://nadi.internal/mcp --header "Authorization: Bearer nadi_your_token"
   ```

   Other programs often use a file such as `mcp.json`:

   ```json
   {
     "mcpServers": {
       "nadi": {
         "type": "http",
         "url": "https://nadi.internal/mcp",
         "headers": { "Authorization": "Bearer nadi_your_token" }
       }
     }
   }
   ```

The address is the one of the dashboard. It doesn't exist on the port for status pages, so your assistant must
be able to reach your private network.

## Tools

| For everyone | |
| --- | --- |
| `nadi_status` | A summary: what is down, open incidents, running maintenance |
| `list_monitors`, `get_monitor` | Monitors and their state |
| `get_response_times` | How fast a monitor was |
| `list_incidents`, `get_incident` | Incidents with their updates |
| `list_maintenance` | Planned, running and past maintenance |

| For Editors and Admins | |
| --- | --- |
| `create_monitor`, `pause_monitor`, `resume_monitor` | Manage monitors |
| `create_incident`, `update_incident`, `acknowledge_incident` | Manage incidents |
| `schedule_maintenance` | Plan maintenance |

## Is that safe?

- A token can do what its owner may do. For an assistant that should only look, use the token of a Viewer.
- Answers never contain passwords, keys or request headers with secrets.
- Nothing can be deleted over MCP, and people and settings can't be changed.
- An assistant reads names, error messages and reports that other people wrote. Read what it wants to publish
  before you say yes: a public incident goes to all your subscribers.

Revoke a token on the same page, and it stops working at once.
