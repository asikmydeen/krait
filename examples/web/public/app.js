"use strict";

const list = document.getElementById("notes");
const state = document.getElementById("state");
const text = document.getElementById("text");

function show(notes) {
  list.replaceChildren(...notes.map(note => {
    const item = document.createElement("li");
    const button = document.createElement("button");
    button.textContent = "Remove";
    button.onclick = () => fetch(`api/notes/${note.id}`, { method: "DELETE" });
    item.append(note.text, button);
    return item;
  }));
}

// The server sends the whole list whenever it changes, and once at the start.
function connect() {
  const ws = new WebSocket(new URL("live", location.href.replace(/^http/, "ws")));
  ws.onopen = () => { state.textContent = "Open this page in a second window"; };
  ws.onmessage = event => show(JSON.parse(event.data));
  ws.onclose = () => {
    state.textContent = "Connecting";
    setTimeout(connect, 1000);
  };
}

document.getElementById("new").onsubmit = async event => {
  event.preventDefault();
  const answer = await fetch("api/notes", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ text: text.value }),
  });
  if (answer.ok) text.value = "";
  else state.textContent = (await answer.json()).error;
};

connect();
