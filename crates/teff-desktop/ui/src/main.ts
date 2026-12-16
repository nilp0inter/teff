import "./styles/tokens.css";
import { mount } from "svelte";
import App from "./App.svelte";

const root = document.getElementById("app");
if (root === null) {
  throw new Error("Missing #app mount point");
}

mount(App, { target: root });
