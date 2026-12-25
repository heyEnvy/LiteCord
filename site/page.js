const demo = document.querySelector('.demo');
const rig = demo.querySelector('.rig');
const scene = demo.querySelector('.scene');
const viewer = document.querySelector('#viewer');
const movie = document.querySelector('#movie');
const video = movie.querySelector('video');
const canTilt = matchMedia('(hover: hover) and (pointer: fine) and (prefers-reduced-motion: no-preference)');

scene.addEventListener('pointermove', event => {
  if (!canTilt.matches) return;
  const {left, top, width, height} = scene.getBoundingClientRect();
  const x = (event.clientX - left) / width;
  const y = (event.clientY - top) / height;
  rig.style.setProperty('--rx', (11 - y * 10) + 'deg');
  rig.style.setProperty('--ry', (x * 11 - 23) + 'deg');
});
scene.addEventListener('pointerleave', () => {
  rig.style.removeProperty('--rx');
  rig.style.removeProperty('--ry');
});

const modes = demo.querySelectorAll('[data-look]');
modes.forEach(button => button.addEventListener('click', () => {
  for (const target of [demo, viewer]) {
    target.classList.toggle('transparent', button.dataset.look === 'transparent');
  }
  modes.forEach(option => option.setAttribute('aria-pressed', option === button));
}));

document.querySelector('.expand').addEventListener('click', () => viewer.showModal());
document.querySelector('.trailer').addEventListener('click', event => {
  if (event.ctrlKey || event.metaKey || event.shiftKey || !movie.showModal) return;
  event.preventDefault();
  movie.showModal();
  video.play().catch(() => { /* Keep native controls available if playback requires another tap. */ });
});
movie.addEventListener('close', () => {
  video.pause();
  video.currentTime = 0;
});
const featureViewer = document.querySelector('#feature-viewer');
document.querySelector('.zoom').addEventListener('click', () => {
  const shot = document.querySelector('.panel.current img');
  const enlarged = featureViewer.querySelector('img');
  enlarged.src = shot.src;
  enlarged.alt = shot.alt;
  featureViewer.showModal();
});
for (const modal of [movie, viewer, featureViewer]) {
  modal.querySelector('.close').addEventListener('click', () => modal.close());
  modal.addEventListener('click', event => {
    if (event.target === modal) modal.close();
  });
}

const features = document.querySelectorAll('[data-shot]');
const panels = document.querySelectorAll('[data-image]');
features.forEach(button => button.addEventListener('click', () => {
  features.forEach(other => other.setAttribute('aria-expanded', other === button));
  panels.forEach(panel => panel.classList.toggle('current', panel.dataset.image === button.dataset.shot));
}));

const menu = document.querySelector('.menu');
const nav = document.querySelector('nav');
const toggleMenu = open => menu.setAttribute('aria-expanded', open);
menu.addEventListener('click', () => toggleMenu(menu.getAttribute('aria-expanded') !== 'true'));
document.addEventListener('click', event => {
  if (!menu.contains(event.target)) toggleMenu(false);
});
document.addEventListener('keydown', event => {
  if (event.key === 'Escape' && menu.getAttribute('aria-expanded') === 'true') {
    toggleMenu(false);
    menu.focus();
  }
});
document.addEventListener('focusin', event => {
  if (!menu.contains(event.target) && !nav.contains(event.target)) toggleMenu(false);
});
