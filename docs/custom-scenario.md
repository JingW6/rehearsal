# Six hours at Cedar Ridge

A remote survey station has six hours of relay access left. Upload now, or wait for the next batch of samples? A signal check takes an hour. Skipping this window leaves the data at the station.

Give Claude Code or Codex this request in the repository.

> Start the Cedar Ridge demo. Compare the four options, then show what changes when an upload takes seven hours. Use only the invented relay log and ask before saving the new estimate.

## Try the decision

1. Run `./start field` or let the agent do it. This opens an isolated folder with the [station pack](../integrations/examples/fieldsite/pack.yaml) and [one invented station](../integrations/examples/fieldsite-intake.txt). In **Today**, choose **Compare choices**. Open a run to see the upload start and whether a receipt arrives in time.
2. In **Sources**, paste the [relay log](../integrations/examples/fieldsite-observation.txt) as a **record**. The matching line is `Cedar Ridge: 7 hours per upload`.
3. Open **Today → What changed → Cedar Ridge**. The estimate is still four hours. Open **Review estimate**. Check the proposed seven hours against the record and consider whether that transfer was typical. Save seven for this exercise.
4. In **Today**, describe a new situation about Cedar Ridge and compare again. A saved change leaves the earlier comparison intact. For a controlled before-and-after comparison, use the same seed as below in both runs.

**What this model measures.** The station’s estimated duration sets the center of the upload-time distribution. The signal check only delays the upload. If a check improves the signal, that benefit needs evidence and a separate rule. The current goal gives no credit for extra samples or for saving energy. A tie or a withheld recommendation is a valid result.

## A reproducible replay

The [end-to-end test](../crates/cli/tests/fieldsite.rs) installs the pack, imports the station, runs all four choices, hands in the relay log through the local document route, confirms the revised estimate and reruns. It then checks the original result again.

| Choice | Start | Arrived within six hours at the original estimate | After the correction |
|---|---|---:|---:|
| Upload now | Immediately | 24 of 40 | 14 of 40 |
| Ask for a signal check | In one hour | 24 of 40 | 7 of 40 |
| Wait for more samples | In three hours | 14 of 40 | 0 of 40 |
| Skip this window | No upload | 0 of 40 | 0 of 40 |

The table uses 40 runs per choice and seed 17. Each run set also tests two alternative values for the weakest input, for 480 runs total. The browser uses its own seed and run count. These are simulated results for fictional data.

To reproduce the table, run `cargo test --locked -p cli --test fieldsite`. To inspect the same calculation yourself, set `folder` to the temporary data folder printed by `./start field`. Run the command once before saving the new estimate and again after saving it.

```sh
./target/debug/rehearsal --data "$folder" simulate cedar-ridge \
  fieldsite/upload_now fieldsite/batch_later fieldsite/check_signal fieldsite/hold \
  --seed 17 --runs 40 --max 40 --wait 60
```

## Adapt this example

Ask your agent to copy [the data-only pack](../integrations/examples/fieldsite/) under a new name. For example, a print shop needs to finish a poster run before pickup.

| Edit | Cedar Ridge | Print shop |
|---|---|---|
| [Kind and events](../integrations/examples/fieldsite/kinds/station.yaml) | Station, upload started, data received | Press, job started, posters ready |
| [Behavior](../integrations/examples/fieldsite/behaviours/transfer.yaml) | Hours per upload | Hours per batch |
| [Choices](../integrations/examples/fieldsite/choices/) | Start now, check first, delay, skip | Start now, proof first, batch, skip |
| [Question](../integrations/examples/fieldsite/questions/arrived.yaml) | Receipt within six hours | Posters ready within four hours |

Keep the same namespace throughout the new files and update the manifest. Preserve the choice that injects a `question` event and the choice with `change: nothing` for the advisor. Make the kind’s numeric `estimate` attribute and behavior’s `reads` agree.

The sample intake starts at 2.5–7.5 hours with a best estimate of four. Intake pads each end by 10% of the width. This gives the same 2–8 bounds as the pack’s initial assumptions. Correcting the best estimate moves the simulated center. The spread still comes from the behavior file. Changing that spread requires an updated pack and replay.

Update the [invented events and expected readings](../integrations/examples/fieldsite/fixtures/) and regenerate the expected run using the kernel’s `run_set` and `log_bytes`. The [fixture builder in the forms tests](../crates/forms/tests/pack.rs) shows how to compute the log for a chosen pack. Check that **World → Model settings → Packs** shows **Runs**, meaning the seeded run reproduced and the fixture checks passed. A real installation needs its own evidence before it earns a measured track record.
