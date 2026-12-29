const add = (parent, tag, className = '', text = '') => {
  const element = parent.appendChild(document.createElement(tag));
  element.className = className;
  element.textContent = text;
  return element;
};
// Not an address to open, because extensions can read those.
const send = (...command) => fetch('/', { method: 'POST', body: command.map(encodeURIComponent).join('/') });
const addIcon = (parent, png, name) => {
  const icon = add(parent, png ? 'img' : 'div', 'icon', png ? '' : [...name][0]?.toUpperCase());
  if (png) Object.assign(icon, { src: 'data:image/png;base64,' + png, alt: '' });
  return icon;
};
const row = (parent, tag, className, name, note) => {
  const element = add(parent, tag, 'row ' + className);
  const text = add(element, 'div', 'text');
  add(text, 'div', '', name);
  add(text, 'div', 'note', note);
  return element;
};
let silence;
const say = (text, ...more) => {
  const status = document.querySelector('#status');
  status.replaceChildren(text, ...more);
  clearTimeout(silence);
  silence = setTimeout(() => status.replaceChildren(), more.length ? 10000 : 5000);
};
const tool = (parent, icon, name, label) => {
  const button = add(parent, 'button', 'tool');
  button.type = 'button';
  button.dataset.tool = icon + name;
  const draw = (icon, name, label) => {
    const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    svg.appendChild(document.createElementNS(svg.namespaceURI, 'use')).setAttribute('href', '#' + icon);
    button.replaceChildren(svg);
    button.title = name;
    button.setAttribute('aria-label', label);
  };
  draw(icon, name, label);
  return Object.assign(button, { draw });
};
const dayName = date => {
  const yesterday = new Date();
  yesterday.setDate(yesterday.getDate() - 1);
  if (date.toDateString() === new Date().toDateString()) return 'Today';
  if (date.toDateString() === yesterday.toDateString()) return 'Yesterday';
  return date.toLocaleDateString(undefined, { weekday: 'long', year: 'numeric', month: 'long', day: 'numeric' });
};
