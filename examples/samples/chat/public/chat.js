// Connects to the Socket route in routes.kscript and shows what the room says.
const room = new URLSearchParams(location.search).get('room') || 'lobby';
document.getElementById('room').textContent = room;
const scheme = location.protocol === 'https:' ? 'wss' : 'ws';
const socket = new WebSocket(`${scheme}://${location.host}/chat/${room}`);
const list = document.getElementById('messages');

function show(text, note) {
  const item = document.createElement('li');
  item.textContent = text;
  if (note) item.className = 'note';
  list.append(item);
}

socket.onmessage = event => {
  const data = JSON.parse(event.data);
  if (data.error) show(data.error, true);
  else if (data.joined) show(`${data.joined} joined`, true);
  else if (data.left) show(`${data.left} left`, true);
  else if (data.room) show(`You are ${data.name}. ${data.online} here.`, true);
  else show(`${data.from}: ${data.text}`);
};
socket.onclose = () => show('Disconnected.', true);

document.getElementById('say').onsubmit = event => {
  event.preventDefault();
  const input = document.getElementById('text');
  socket.send(input.value);
  input.value = '';
};
