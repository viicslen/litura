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
