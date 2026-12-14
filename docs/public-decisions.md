# What might someone do next?

> Use the public sources or book passages I choose. Tell me what action we could observe, the strongest alternative, and what would change your assessment. Show the sources on a map. Ask before saving.

**Try it with invented data.** Run `./start case`. Aster Audio has shown a prototype that both plays and records audio. Will it announce a combined product by June 2027?

1. In **World**, select **Design talk → Show Design talk**. A demonstration shows the idea was possible. It leaves the release date open.
2. Go back and select **Pilot report → Show Pilot report**. During long interviews the battery failed. Shipping a player alone remains plausible.
3. Open **One device → Review connections**. Suppose the pilot used an older battery. Change the strength of **Challenged by** to **Weak**. This revises your interpretation. The pilot report stays intact.
4. **Review a source** suggests the next check. Ask for a dated endurance test on the current prototype. When the announcement arrives, record what actually happened separately.

## Two ways to use real sources

**A current question.** Ask whether a particular executive will publicly announce a service expansion by a date you choose. Search for direct statements and the latest operating report. Distinguish an announcement by that person from a company update. Service in an existing city and plans for a new city are different signals. A dated launch announcement would be stronger evidence. If the specified speaker never addresses it, follow the resolution rule you agreed on in advance.

**A historical replay.** Give the agent an excerpt with a page or chapter, or ask it to search a public archive. Pick a date. Set aside later information, including hindsight in biographies. Compare two actions from that point in time before revealing the outcome. A question about what a historical figure would do today has no observable answer. Keep it as a counterfactual.

## How the agent builds the map

Use [the example world](../integrations/examples/hypothesis-world.json) as a template and follow [preview and approval](custom-scenario.md#bring-your-own-context). The agent can write the file for you.

- Make the claim a **hypothesis** card with a deadline, observable outcome and alternative. Use a separate **source** card for each dated item. Include the publication, speaker, date and location in the description. Keep quotations short. Distinguish a book's author from the person quoted.
- Link the hypothesis to supporting and conflicting evidence. Describe why the arrow matters. Direction and strength express an interpretation. A repeat of the same article adds no independent evidence.
- Open **World** with the returned hypothesis ID using `/world?focus=<id>` in the signed-in browser. If `context` returns a local link, respect that boundary. For a changed assumption, review the connection. For new evidence, preview just the new card and its link to the existing ID.
- To add a decision principle from a book, use **Methods** with an approved passage. Review the interpretation before mapping it to a choice. A contact reply model cannot estimate a product launch. A numerical comparison needs an [executable model](custom-scenario.md), meaningful inputs and an outcome both choices can answer. Without those, give a qualitative assessment with a specific next check.

An evidence map can support a decision before any simulation is appropriate. Never count a guess or a simulated event as an observation.
