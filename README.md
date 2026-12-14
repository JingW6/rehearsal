# Rehearsal

Rehearsal is a local decision simulator. Compare your options, practise what to say, then check the forecast against what actually happened.

[![A birthday kite arrives too late. Rewind to compare ordering today with waiting a week.](docs/media/birthday-kite/preview.gif)](docs/media/birthday-kite/film.mp4)

[**Watch The Birthday Kite · 42 seconds**](docs/media/birthday-kite/film.mp4) · [How the comparison works](docs/media/birthday-kite/README.md)

A parent has two weeks to get a birthday gift. Order now or wait a week? Rehearsal shows how often the kite arrived late in each set of runs. The parent decides what to do.

[Watch Before Monday · 52 seconds](docs/media/rehearsal.mp4) · [Read Maya’s story](docs/media/README.md) · [Play Monday offline](docs/monday.html)

Both stories use invented examples. Maya’s replies come from the preview. In the standard build you can practise a draft and check past messages. Rehearsal never sends the draft or moves money.

## Quickstart

Open this repository in **Claude Code or Codex** and give the agent one request.

### Start your own folder

> Set up Rehearsal for me. Open it in my browser and help me compare my first decision. Ask before importing anything.

The agent checks the [build tools](#build-tools), builds the app, creates or reopens your local folder and opens **Today**. The first build can take a few minutes. A new personal folder starts empty. Tell the agent what you're deciding. It can draft a person or project for you to review in **World**.

The [project skill](integrations/skills/rehearsal/SKILL.md) works from this checkout. No plugin installation, model key or MCP setup is required. You can also call it explicitly with `/rehearsal` in Claude Code or `$rehearsal` in Codex.

[Use an existing connector](#use-a-connector-you-already-have) · [Create an entity and draw a link](#draw-the-relationship) · [Check forecast accuracy](#did-the-forecasts-get-better)

### Try the demo first

> Start the Rehearsal demo. Open it in my browser and walk me through Maya’s decision using only the example data.

The demo uses a separate temporary folder and two invented messages. You can ask the agent to stop it at any time.

**Just looking?** Ask “Open the Rehearsal tour” or open [docs/tour.html](docs/tour.html) from the checkout. The six stories, [interactive map](docs/tour.html#loop) and command guide work offline, with no build.

### Maya’s decision

1. In **Today**, find Maya’s review request and choose **Compare choices**. A new folder has no track record, so the app can hold back a recommendation. You can still compare.
2. In **Compare**, read the reply question and its range. Choose **Open the runs** to follow one possible outcome. Return to **Compare choices**.
3. Beside **Send them the message now**, choose **Rehearse**. Try “Could you review section two by Friday?” Choose **Ask about Maya** and ask “What did Maya say about the river survey?” Read her message from `demo-mail`. Choose **Back to draft**, then **Practise draft**. This build offers wording practice. Personal replies require a connected model and a current fidelity pass.
4. Return to **Compare choices**. When the runs finish, choose **I’m taking this** on that same option. Find Maya’s open two-day forecast in **Ledger**. The draft stays local.

[![One captured simulation. Both message options tie at 45% of runs with a reply. The recommendation is held back.](web/shots/live/tour-compare-light.png)](docs/tour.html#review/2)

This is one run of the demo. The percentages are shares of simulated outcomes. They can change when you run it again.

### Try another story

| Ask your agent | What to look for |
|---|---|
| [Show me how Cedar Mill affects packing time.](docs/tour.html#world) | **World** links a supplier to an estimate. Open either end of the arrow. Try a new kind, a number or a relationship with **Add something**. |
| [Show me how an unanswered request surfaces.](docs/tour.html#evidence) | **Sources** shows imports and read access. **Today** groups suggestions and commitments. A controlled mail replay shows how later evidence corrects a score or citation. |
| [Start the calibration demo.](docs/tour.html#calibration) | **Ledger** compares three months of reply forecasts. See an improvement, then spot a change that the overall reply rate hides. |
| [Help me test a new review policy.](docs/tour.html#policy) | **World → Methods** separates a policy from what actually happened. Review each draft, edit a belief on Maya’s card and inspect its change log. |
| [Show me the cash buffer example.](docs/tour.html#money) | A replay compares 500 paths per choice and checks a later statement. No live bank account is used. |
| [Show me the commands.](docs/tour.html#commands) | The guide groups every public command by task. It marks optional downloads and settings separately. |

[![Cedar Mill points to Packing time. The proposed link increases delay and has strong stated influence.](web/shots/live/tour-graph-light.png)](docs/tour.html#world/4)

### Did the forecasts get better?

Ask **“Start the calibration demo”** or run `./start calibration`. This opens **Ledger** in a fresh folder with 180 scored forecasts from invented mail. The app calculates the adjustments and scores. No mailbox connection is needed.

1. Select **Sep 2026**. Maya and Dan reply to 60% and 40% of requests. The model expected 90% and 10%.
2. Select **Oct 2026**. The weekly adjustment uses earlier results. The new forecasts are 59.4% and 40.6%. The original forecasts stay on record.
3. Select **Nov 2026**. The reply rates shift to 30% and 70%. The overall rate is still 50%, but calibration error jumps from 0.6 to 29.7 percentage points. Check both groups before relying on the forecast.

[![October’s forecasts are close to the observed reply rates. The monthly rows show the error falling and then rising again.](web/shots/live/calibration-oct-light.png)](docs/tour.html#calibration/2)

[Walk through the three months offline](docs/tour.html#calibration) · [How the scores are calculated](web/README.md#calibration-over-time)

### Use a connector you already have

In **Sources → Use a connector in Claude Code or Codex**, copy the request or tell your agent what you want.

> Use my existing Gmail connection. Show me the account, folder and search before reading. Import only the last seven days of messages with [reviewer’s email] about [project] into my own Rehearsal folder. Draft the reviewer and project in World. After I confirm them, propose a Reviews link.

The agent reads through its approved account and hands selected records to local storage. A one-time import needs no second sign-in to Rehearsal. Check the imported count in **Sources**. The demo uses [two invented messages](integrations/examples/cedar-review.json) instead of connecting to an account. [Connector access and limits](integrations/README.md#use-an-existing-connector)

### Draw the relationship

You can start with a sentence, even without a connector. Try this in the demo.

> In World, define a supplier type and add Valley Box as a supplier. It ships boxes to us. Show me the drafts, then help me link Valley Box to Packing time with “Adds delay”. Mark the effect as an assumption.

To do the same by hand, follow these steps.

1. In **World → Add something**, choose **A person** or **An entity**. For a new category, create **A kind** first, such as `supplier`.
2. Choose **Save draft**, review the details, then **Confirm**. Once the kind is ready, choose **An entity**, name it **Valley Box**, select `yours/supplier` and confirm its draft. Each confirmed entity appears as a node.
3. Choose **A link between entities**. Set **From** to Valley Box, **To** to Packing time and **Name** to Adds delay. Choose the direction and strength of the assumed influence, review and confirm. Select a node or either name below the graph to inspect its card.

A link records your interpretation. Simulation also needs compatible behaviours, choices and a measurable outcome. [Walk through a custom type and link](docs/tour.html#world)

### Where your data lives

The [launcher](start) runs as `./start` for personal use and `./start demo` for Maya’s example. To add someone yourself, choose **Today → Add a person**, describe one exchange, **Save draft**, review and **Confirm**.

- **Data stays separate.** Each demo uses a new temporary directory. Normal startup uses `REHEARSAL_HOME` or `~/Rehearsal`. If that default is a Git checkout, the launcher uses `~/.rehearsal` instead. For direct CLI commands, pass `--data` with the printed folder. Closing a tab leaves the server running. Ask the agent to stop the demo or use the printed `down` command. Stopping preserves the folder.
- **Use care with personal records.** The app stores records on disk. Encryption at rest, complete deletion and signed downloads are tracked in [#34](https://github.com/windoliver/rehearsal/issues/34). Ledger CSV exports forecasts and corrections only.
- **Imports are optional.** For the [sample mailbox](crates/server/tests/fixtures/mail/first.mbox), enter `sam@example.com` under **Your email addresses**, then select **Export file → Add a source**. Expect two records. Automatic mail forecasts also need a compatible reply question and matching recipient. The bundled people pack supports the decision example above. [How the controlled mail replay works](web/README.md#live-browser-example).

## Build tools

For a source build on macOS or Linux, use Bash, Rust with Cargo (workspace minimum 1.89), a C/C++ toolchain and linker, and Node.js with npm (20.19+ on Node 20 or 22.12+). The launcher installs locked project dependencies and builds the screens before Cargo embeds them. The tour only needs a browser and the checkout.

<details>
<summary>Manual build, private sign-in and troubleshooting</summary>

Run from the repository root.

```sh
npm --prefix web ci
npm --prefix web run build
cargo build --locked -p cli
demo=$(mktemp -d)
./target/debug/rehearsal --data "$demo" up
./target/debug/rehearsal --data "$demo" status
```

This manual route starts an empty folder. Open the private **Open the screens** link in your own browser. Keep it out of chats and logs. If the launcher could not open a browser, use the fallback command it printed in a private terminal. A bare server address cannot sign you in.

If the screens are missing or old, stop that folder’s server, build the web files first and start the new binary. `up` reuses an existing server for the same folder.

```sh
./target/debug/rehearsal --data "$demo" down
```

</details>

<details>
<summary>More about the screens</summary>

Choose **Describe a situation** on **Today** and select a person, project or account to see editable examples. In **Compare**, open **How to read these numbers** for help with the chart. In **Rehearse**, use **Ask about** to check past messages. Choose **Back to draft** to keep the evidence in view while editing.

[Explore all eight screens](web/README.md#fixture-preview) · [See light and dark themes](web/README.md#screenshots) · [Read the design](docs/design.html)

</details>

## Verify locally

Install Playwright Chromium with `npx --prefix web playwright install chromium` after the build. The model checks need Python 3, Java 11+ and the [verified TLA+ tools](spec/README.md). Run `./preflight` for the workspace, browser tests and 46 model checks. Tests use invented data and recorded responses. No live accounts or paid calls are needed.

See the [screen guide](web/README.md), [design](docs/design.html), [build rules](CLAUDE.md) and [open issues](https://github.com/windoliver/rehearsal/issues). The roadmap runs through [Contract](https://github.com/windoliver/rehearsal/issues/1), [Parts](https://github.com/windoliver/rehearsal/issues/2), [Loop](https://github.com/windoliver/rehearsal/issues/3), [Model](https://github.com/windoliver/rehearsal/issues/4), [Decide](https://github.com/windoliver/rehearsal/issues/5), [Fields](https://github.com/windoliver/rehearsal/issues/6) and [Reach](https://github.com/windoliver/rehearsal/issues/7).
