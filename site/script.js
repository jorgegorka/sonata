// The demo workflow. Its steps match the Launch page workflow in scripts/site/tempo.js.
const tour = document.querySelector('.tour');
const tools = {
  claude: {name: 'Claude Code', company: 'Anthropic'},
  codex: {name: 'Codex', company: 'OpenAI'},
  grok: {name: 'Grok', company: 'xAI'},
  opencode: {name: 'OpenCode'}, // Its company depends on the model.
  antigravity: {name: 'Antigravity', company: 'Google'},
};
const bots = {
  write: {name: 'Writer', tool: 'grok'},
  review: {name: 'Editor', tool: 'claude'},
  page: {name: 'Web', tool: 'codex'},
};
const script = [
  {step: 'write', says: 'is writing the copy.'},
  {step: 'review', says: 'found a claim that isn’t in the specs. The copy goes back to the writer.', back: true},
  {step: 'write', says: 'is fixing the claim. This is round 2 of 3.'},
  {step: 'review', says: 'checked the new version. It passes.'},
  {step: 'page', says: 'is building the page and checking it on a phone and a desktop.'},
  {step: 'approval'},
];
const PAGE = 4, APPROVAL = 5, DONE = 6;
const steps = [...tour.querySelectorAll('.step')];
const stepId = el => el.id.slice('step-'.length);
const runButton = tour.querySelector('#run');
const approve = tour.querySelector('#approve');
const changes = tour.querySelector('#changes');
const narrow = matchMedia('(max-width: 1080px)');
const calm = matchMedia('(prefers-reduced-motion: reduce)');
let selected = 'review';
let at = -1; // Position in the script; -1 before the first run.
let revised = false;
let timer;

function setText(el, text) {
  // Leave unchanged status text alone so screen readers don't repeat it.
  if (el.textContent !== text) el.textContent = text;
}

function statusText() {
  if (at < 0) return 'Choose the AI for each bot, then run the workflow.';
  if (at === APPROVAL) return 'The page is ready. The workflow is waiting for you.';
  if (at === DONE) return 'Approved. Tempo’s launch page is done.';
  const {step, says} = script[at];
  const bot = bots[step];
  return bot.name + ', on ' + tools[bot.tool].name + ', ' + (revised ? 'is making the changes you asked for.' : says);
}

function render() {
  for (const el of steps) {
    const id = stepId(el);
    const bot = bots[id];
    const past = script.slice(0, at + 1).filter(s => s.step === id).length;
    const visits = past + (revised && at >= (id === 'approval' ? APPROVAL : PAGE) && (id === 'page' || id === 'approval') ? 1 : 0);
    el.classList.toggle('selected', id === selected);
    el.classList.toggle('current', script[at]?.step === id);
    el.classList.toggle('passed', at > script.findLastIndex(s => s.step === id && !s.back) || (id === 'write' && at > 0));
    el.classList.toggle('returned', id === 'review' ? at >= 1 : id === 'approval' && revised);
    el.querySelector('button').setAttribute('aria-pressed', id === selected);
    const badge = el.querySelector('.visits');
    badge.hidden = visits < 2;
    badge.textContent = '×' + visits;
    if (bot) {
      el.querySelector('.tool i').dataset.tool = bot.tool;
      el.querySelector('.tool span').textContent = tools[bot.tool].name;
    }
  }
  tour.querySelector('.done').classList.toggle('visited', at === DONE);

  const bot = bots[selected];
  tour.querySelector('.cast fieldset').hidden = !bot;
  if (bot) {
    tour.querySelector('legend').textContent = bot.name + ' runs on';
    tour.querySelector('[name=provider][value=' + bot.tool + ']').checked = true;
  }
  tour.querySelector('.cast-note').textContent = bot
    ? 'The choice belongs to the bot. In Sonata you also set its model, instructions and skills.'
    : 'No bot does this step. The workflow stops here until you decide.';
  const company = tools[bots.write.tool].company;
  setText(tour.querySelector('.advice'), company && company === tools[bots.review.tool].company
    ? 'Writer and Editor both use ' + company + '. The workflow runs either way, but a check from another AI company catches more mistakes.'
    : '');

  setText(tour.querySelector('.run-status'), statusText());
  const waiting = at === APPROVAL;
  const hadFocus = [runButton, approve, changes].includes(document.activeElement);
  runButton.hidden = waiting;
  approve.hidden = changes.hidden = !waiting;
  runButton.textContent = at < 0 ? 'Run workflow' : at === DONE ? 'Run again' : 'Next step';
  // Keep keyboard focus in the controls when the focused button goes away.
  if (hadFocus && document.activeElement !== (waiting ? approve : runButton)) {
    (waiting ? approve : runButton).focus({preventScroll: true});
  }
}

function moveTo(position) {
  clearTimeout(timer);
  at = position;
  render();
  // With reduced motion, visitors move on with Next step.
  if (at >= 0 && at < APPROVAL && !calm.matches) timer = setTimeout(() => moveTo(at + 1), 3400);
}

for (const el of steps) {
  el.querySelector('button').addEventListener('click', () => {
    selected = stepId(el);
    render();
    // On narrow screens the choices sit below the steps.
    if (narrow.matches) tour.querySelector('.cast').scrollIntoView({block: 'nearest'});
  });
}
for (const input of tour.querySelectorAll('[name=provider]')) {
  input.addEventListener('change', () => {
    bots[selected].tool = input.value;
    render();
  });
}
runButton.addEventListener('click', () => {
  if (at === DONE) {
    revised = false;
    moveTo(0);
  } else moveTo(at + 1);
});
approve.addEventListener('click', () => moveTo(DONE));
changes.addEventListener('click', () => {
  revised = true;
  moveTo(PAGE);
});
tour.classList.add('interactive');
tour.querySelector('.desk').hidden = false;
render();

// Leave release links and command text usable even without clipboard access.
for (const button of document.querySelectorAll('[data-copy]')) {
  const commands = document.getElementById(button.dataset.copy);
  const status = button.closest('article, details').querySelector('.copy-status');
  if (!navigator.clipboard?.writeText) continue;
  button.hidden = false;
  button.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(commands.textContent.trim());
      status.textContent = 'Copied.';
    } catch {
      status.textContent = 'Select the command above to copy it manually.';
    }
  });
}

const architecture = document.querySelector('#linux-architecture');
architecture.closest('label').hidden = false;
function showArchitecture() {
  for (const group of document.querySelectorAll('[data-arch]')) {
    group.hidden = group.dataset.arch !== architecture.value;
  }
}
architecture.addEventListener('change', showArchitecture);
showArchitecture();

const platforms = document.querySelector('.platforms');
const packages = [...document.querySelectorAll('[data-platform]')];
function showPlatform(id) {
  packages.forEach((panel, i) => {
    panel.hidden = panel.id !== id;
    if (panel.hidden) platforms.children[i].removeAttribute('aria-current');
    else platforms.children[i].setAttribute('aria-current', 'true');
  });
}
function followPlatform() {
  const panel = packages.find(el => '#' + el.id === location.hash);
  if (panel) showPlatform(panel.id);
}
platforms.hidden = false;
showPlatform(/Linux/.test(navigator.platform) && !/Android/.test(navigator.userAgent) ? 'linux' : 'macos');
followPlatform();
window.addEventListener('hashchange', followPlatform);
for (const link of document.querySelectorAll('.setup a[href^="#"]')) {
  link.addEventListener('click', event => {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    history.replaceState(null, '', link.hash);
    showPlatform(link.hash.slice(1));
    platforms.querySelector('[aria-current]').focus({preventScroll: true});
    if (platforms.getBoundingClientRect().top < 0) platforms.scrollIntoView();
  });
}

// A play button over the poster. Without scripts the video keeps the browser's own controls.
const film = document.querySelector('.film video');
const play = document.querySelector('.film button');
film.controls = false;
play.hidden = false;
play.addEventListener('click', () => {
  play.hidden = true;
  film.controls = true;
  film.focus({preventScroll: true});
  film.play().catch(() => {}); // The controls are there if the browser refuses.
});

// Let readers inspect small text without leaving their place.
const zoom = document.querySelector('dialog');
const enlarged = zoom.querySelector('img');
for (const image of document.querySelectorAll('picture img, img.window')) {
  image.tabIndex = 0;
  image.setAttribute('role', 'button');
  image.setAttribute('aria-label', 'Enlarge screenshot. ' + image.alt);
  image.addEventListener('click', () => {
    enlarged.src = image.currentSrc;
    enlarged.alt = image.alt;
    zoom.showModal();
  });
  image.addEventListener('keydown', event => {
    if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      image.click();
    }
  });
}
zoom.addEventListener('click', event => {
  if (event.target === zoom || event.target === enlarged) zoom.close();
});
