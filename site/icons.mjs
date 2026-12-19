// All icons use the same 24-unit grid so labels align in both sidebars.
const lines = {
  book: 'M12 6Q7 3 2 5v15q5-2 10 1 5-3 10-1V5q-5-2-10 1v15',
  bolt: 'M14 2 4 14h7l-1 8 10-12h-7z',
  plug: 'm14 7 4-4m-1 7 4-4M11 5l8 8m-7-7-4 4a4.25 4.25 0 0 0 6 6l4-4m-10 4-5 5',
  grid: 'M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z',
  layers: 'M2 7l10-5 10 5-10 5zM2 12l10 5 10-5M2 17l10 5 10-5',
  box: 'm12 2 9 5v10l-9 5-9-5V7zM3 7l9 5 9-5m-9 5v10M7.5 4.5l9 5',
  code: 'm7 7-5 5 5 5m10-10 5 5-5 5M14 4l-4 16',
  braces: 'M8 3H7a2 2 0 0 0-2 2v4q0 3-3 3 3 0 3 3v4a2 2 0 0 0 2 2h1m8-18h1a2 2 0 0 1 2 2v4q0 3 3 3-3 0-3 3v4a2 2 0 0 1-2 2h-1',
  chat: 'M21 11a9 9 0 0 1-13 8l-5 2 1.5-5A9 9 0 1 1 21 11z',
  terminal: 'm4 6 6 6-6 6m9 0h7',
  flow: 'M9 3h6v5H9zM3 16h6v5H3zM15 16h6v5h-6zM6 16v-4h12v4M12 8v4',
  check: 'm4 12 5 5L20 6',
  search: 'M18 10.5a7.5 7.5 0 1 1-15 0 7.5 7.5 0 0 1 15 0ZM16 16l5 5',
  menu: 'M3 6h18M3 12h18M3 18h18',
  close: 'M6 6l12 12M18 6 6 18',
  moon: 'M20.8 14.1A9 9 0 0 1 9.9 3.2 9 9 0 1 0 20.8 14.1Z',
  sun: 'M17 12a5 5 0 1 1-10 0 5 5 0 0 1 10 0ZM12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.4 1.4m11.2 11.2L19 19M19 5l-1.4 1.4M6.4 17.6 5 19',
  list: 'M8 6h13M8 12h9M8 18h11M3 6h.5M3 12h.5M3 18h.5',
  copy: 'M9 8h10q2 0 2 2v10q0 2-2 2H9q-2 0-2-2V10q0-2 2-2ZM16 5V4a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v10a2 2 0 0 0 2 2',
  eye: 'M2 12q10-16 20 0-10 16-20 0Zm13 0a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z',
  reset: 'M3 10a9 9 0 1 1 1.5 8M3 4v6h6',
  expand: 'M9 4H4v5m11-5h5v5M4 15v5h5m11-5v5h-5',
  right: 'M4 12h16m-6-6 6 6-6 6',
  left: 'M20 12H4m6-6-6 6 6 6',
  outside: 'M6 18 18 6M7 6h11v11',
  edit: 'M3 21l1-5L17 3q1-1 2 0l2 2q1 1 0 2L8 20zM15 5l4 4',
  issue: 'M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0ZM12 8v5m0 3v.1',
};

const brands = {
  github: '<path fill="currentColor" d="M12 .7A11.6 11.6 0 0 0 8.3 23.3c.6.1.8-.3.8-.6v-2.2c-3.2.7-3.9-1.4-3.9-1.4-.5-1.3-1.3-1.7-1.3-1.7-1-.7.1-.7.1-.7 1.2.1 1.8 1.2 1.8 1.2 1 1.8 2.7 1.3 3.4 1 .1-.7.4-1.2.7-1.5-2.6-.3-5.3-1.3-5.3-5.7 0-1.3.4-2.3 1.2-3.1-.1-.3-.5-1.5.1-3.1 0 0 1-.3 3.2 1.2a11 11 0 0 1 5.8 0c2.2-1.5 3.2-1.2 3.2-1.2.6 1.6.2 2.8.1 3.1.8.8 1.2 1.8 1.2 3.1 0 4.4-2.7 5.4-5.3 5.7.4.4.8 1.1.8 2.2v3.1c0 .3.2.7.8.6A11.6 11.6 0 0 0 12 .7Z"/>',
  rust: '<circle cx="12" cy="12" r="10" stroke="currentColor" stroke-width="3.7" stroke-dasharray="2 1.15"/><circle cx="12" cy="12" r="8.6" stroke="currentColor" stroke-width="1.8"/><path fill="currentColor" fill-rule="evenodd" d="M5 7h10q5 2 1 5 2 .5 2 3h2l-1 2q-4 1-4-2 0-2-2-2h-2v2h2v2H5v-2h2V9H5zm6 2v2h3q2-1 0-2z"/>',
  typescript: '<rect x="1" y="1" width="22" height="22" rx="3" fill="#3178c6"/><path d="M5 11h8m-4 0v10m11-9c-3-3-7 1-3 3s4 6-3 4" stroke="white" stroke-width="2.2"/>',
  swift: '<rect x="1" y="1" width="22" height="22" rx="5" fill="#ff5c31"/><path fill="white" d="M4 6q7 6 10 7L7 5q5 4 9 6 1-3-1-7 6 5 4 12 2 1 1 4-2-3-5-1-6 2-12-5 5 3 10 1Z"/>',
  python: '<path fill="#3476ab" d="M12 1q-6 0-6 3v3h6v1H4q-4 0-3 7 0 2 4 2v-2q0-4 4-4h6q3 0 3-3V4q0-3-6-3"/><path fill="#ffca34" d="M12 23q6 0 6-3v-3h-6v-1h8q4 0 3-7 0-2-4-2v2q0 4-4 4H9q-3 0-3 3v4q0 3 6 3"/><g fill="white"><circle cx="9" cy="4" r="1.2"/><circle cx="15" cy="20" r="1.2"/></g>',
  go: '<path fill="#00a6ce" d="M0 9h6l-1 1H0zm1 2h4l-1 1H1zm1 2h2v1H2zm14-4-3 1q-3-2-5 1-2 4 2 4l2-1H9l1-2h6q-1 7-8 6-6-2-2-9 6-6 10 0"/><ellipse cx="19.4" cy="12" rx="3.6" ry="4.5" stroke="#00a6ce" stroke-width="2.3" transform="rotate(25 19 12)"/>',
  kotlin: '<path fill="#8847f4" d="M1 1h22L12 12l11 11H1z"/><path fill="#eb4c9a" d="M1 1h22L1 17Z"/><path fill="#fd8c46" d="M1 1h12L1 9Z"/>',
  c: '<path fill="#4674ac" d="M12 0 23 6v12l-11 6L1 18V6z"/><path d="M17 9a6 6 0 1 0 0 6" stroke="white" stroke-width="3.5"/>',
};

export function icon(name) {
  const path = brands[name] || `<path stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8" d="${lines[name]}"/>`;
  return `<svg class="icon ${name}" viewBox="0 0 24 24" aria-hidden="true" fill="none">${path}</svg>`;
}
