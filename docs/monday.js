// The local player replays the invented atlas-slip, rehearse and ledger fixtures.
// Each branch is a choice, not an instruction to contact a person or start a job.
function playMonday(root) {
  const choices = [
    ["Tell Maya today", 4, 35, "Maya hears it from you. You can ask Daniel for help after you tell her."],
    ["Ask Daniel first", 22, 52, "You get help more often, but Maya may hear about the delay from Daniel."],
    ["Wait until Thursday", 47, 18, "Waiting gives you time to plan. It also gives someone else more time to tell Maya."]
  ];
  const box = document.createElement("section");
  box.className = "monday";
  root.replaceChildren(box);
  box.innerHTML = `
    <div class="monday-scene">
      <div class="pixel-window" aria-hidden="true"></div>
      <div>
        <span class="eyebrow">Monday · 9:12 am</span>
        <h2>Two weeks behind.</h2>
        <p>You need help. Your manager, Maya, wants to hear about delays right away. Daniel could lend you an engineer.</p>
      </div>
    </div>
    <div class="monday-play">
      <span class="eyebrow">Rehearsal  /  Fictional example</span>
      <h1>Who do you tell first?</h1>
      <div role="group" aria-label="Try a choice" class="monday-choices">
        ${choices.map(([name]) => '<button type="button" aria-pressed="false">' + name + '</button>').join("")}
      </div>
      <div class="monday-result" aria-live="polite" aria-atomic="true"></div>
      <div class="monday-actions">
        <button type="button" class="advance" hidden></button>
        <button type="button" class="rewind" hidden>Rewind</button>
      </div>
    </div>`;
  const pick = box.querySelectorAll(".monday-choices button");
  const result = box.querySelector(".monday-result");
  const next = box.querySelector(".advance");
  const back = box.querySelector(".rewind");
  const shot = box.querySelector(".monday-scene");
  function frame(scene, label, content) {
    const desk = document.createElement("div");
    desk.className = "pixel-window";
    desk.setAttribute("aria-hidden", "true");
    desk.dataset.scene = scene;
    shot.firstElementChild.replaceWith(desk);
    result.innerHTML = "<div>" + content + "</div>";
    next.textContent = label;
    next.hidden = !label;
    back.hidden = false;
  }
  function choose(i) {
    const [, hears, help, note] = choices[i];
    const bar = (title, value) => `<div class="monday-stat"><span>${title}</span><b>${value}%</b>
      <div aria-hidden="true"><i style="width:${value}%"></i></div></div>`;
    pick.forEach((b, k) => b.setAttribute("aria-pressed", String(k === i)));
    frame("write", i === 0 ? "Practise a draft" : "Try telling Maya first", `
      <small>Recorded example · 200 simulations per choice</small>
      ${bar("Maya hears it from someone else",hears)}
      ${bar("Daniel lends an engineer",help)}
      <p>${note}</p>`);
    next.onclick = i === 0 ? practise : () => choose(0);
  }
  function practise() {
    frame("write", "See what happened", `
      <small>Draft · Nothing sent</small>
      <h2>“We’re two weeks behind. Can we talk?”</h2>
      <p><b>9 of 20 simulated replies</b> ask for a written plan.</p>
      <p>So you add a proposal. “We can launch on time if we delay reporting.”</p>`);
    next.onclick = () => {
      frame("reflect", "", `<small>After you send the message yourself · Fictional outcome</small>
        <h2>“Send me the plan in writing first, then let’s talk.”</h2>
        <p>Maya heard it from you, and your plan is ready. Rehearsal can now check the forecast against her reply.</p>`);
      back.focus({preventScroll:true});
    };
  }
  function reset() {
    pick.forEach(b => b.setAttribute("aria-pressed", "false"));
    frame("read", "", `<small>A past message from Maya</small>
      <h2>“Flag it the day you know, even if the plan isn’t ready.”</h2>
      <p>Choose a first move to see how it played out in the simulations.</p>`);
    back.hidden = true;
  }
  pick.forEach((button, i) => button.onclick = () => choose(i));
  back.onclick = () => { reset(); pick[0].focus(); };
  reset();
}
