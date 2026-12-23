const tour = document.querySelector('.tour');
const chapters = [...tour.querySelectorAll('.chapters button')];
const scenes = [...tour.querySelectorAll('.stage article')];
const wide = matchMedia('(min-width: 901px)');
const restart = document.querySelector('#restart');
const choices = tour.querySelectorAll('[data-choice]');
let current = 0;
let choice = null;

function showScene(index, focus = true) {
  current = index;
  chapters.forEach((button, i) => {
    if (i === index) button.setAttribute('aria-current', 'step');
    else button.removeAttribute('aria-current');
    scenes[i].hidden = wide.matches && i !== index;
  });
  for (const button of choices) {
    button.setAttribute('aria-pressed', button.dataset.choice === choice);
  }
  // A direct jump to chapter four previews one clearly labeled example.
  tour.querySelector('.sample').hidden = choice !== null;
  for (const el of tour.querySelectorAll('[data-result]')) {
    el.hidden = el.dataset.result !== (choice ?? 'preorders');
  }
  if (focus) {
    scenes[index].querySelector('h3').focus({preventScroll: true});
    const target = wide.matches ? tour.querySelector('.chapters') : scenes[index];
    target.scrollIntoView({block: 'start'});
  }
}

function layoutTour() {
  tour.querySelector('.chapters').hidden = !wide.matches;
  for (const button of tour.querySelectorAll('.next')) button.hidden = !wide.matches;
  showScene(current, false);
}

chapters.forEach((button, i) => {
  button.addEventListener('click', () => showScene(i, false));
  button.addEventListener('keydown', event => {
    const count = chapters.length;
    const target = {ArrowLeft: (i+count-1)%count, ArrowRight: (i+1)%count, Home: 0, End: count-1}[event.key];
    if (target === undefined) return;
    event.preventDefault();
    chapters[target].focus();
    showScene(target, false);
  });
  scenes[i].querySelector('.next')?.addEventListener('click', () => showScene(i+1));
});

for (const group of tour.querySelectorAll('.views')) {
  const views = [...group.querySelectorAll('[data-view]')];
  if (!views.length) continue;
  const picker = document.createElement('div');
  picker.className = 'view-picker';
  function select(index) {
    views.forEach((view, i) => {
      view.hidden = index !== i;
      picker.children[i].setAttribute('aria-pressed', index === i);
    });
  }
  views.forEach((view, i) => {
    const button = document.createElement('button');
    button.textContent = view.dataset.view;
    button.addEventListener('click', () => select(i));
    picker.append(button);
  });
  group.append(picker);
  restart.addEventListener('click', () => select(0));
  if (group.dataset.result) {
    for (const choiceButton of choices) choiceButton.addEventListener('click', () => select(0));
  }
  select(0);
}

for (const button of choices) {
  button.addEventListener('click', () => {
    choice = button.dataset.choice;
    showScene(3);
  });
}
tour.querySelector('.revise').addEventListener('click', () => showScene(2));
restart.addEventListener('click', () => {
  choice = null;
  showScene(0);
});
restart.hidden = tour.querySelector('.choices').hidden = tour.querySelector('.revise').hidden = false;
tour.classList.add('interactive');
wide.addEventListener('change', layoutTour);
layoutTour();

if ('IntersectionObserver' in window) {
  const observer = new IntersectionObserver(([entry]) => {
    if (entry.isIntersecting) {
      entry.target.classList.add('play');
      observer.disconnect();
    }
  }, {threshold: .45});
  observer.observe(document.querySelector('.workflow'));
}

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

// Let readers inspect small text without leaving their place in the tour.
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
