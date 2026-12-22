import "./styles/tokens.css";
import { mount } from "svelte";
import App from "./App.svelte";
import { bootstrapBackend } from "./api/bootstrap";
import { TeffStore } from "./state/appStore.svelte";

const root = document.getElementById("app");
if (root === null) {
  throw new Error("Missing #app mount point");
}

const result = await bootstrapBackend();
if (!result.ok) {
  // Never fall back to demo when hosted startup fails.
  const panel = document.createElement("div");
  panel.setAttribute("role", "alert");
  panel.style.cssText =
    "max-width:520px;margin:12vh auto;padding:24px;border:1px solid #d0d7de;border-radius:10px;font-family:system-ui,sans-serif;";
  const heading = document.createElement("h1");
  heading.textContent = "Unable to start Teff";
  heading.style.cssText = "font-size:18px;margin:0 0 8px;";
  const detail = document.createElement("p");
  detail.textContent = result.error.message;
  detail.style.cssText = "margin:0 0 8px;color:#57606a;";
  const code = document.createElement("code");
  code.textContent = result.error.code;
  panel.append(heading, detail, code);
  root.replaceChildren(panel);
} else {
  const store = new TeffStore(result.backend);
  mount(App, { target: root, props: { store } });

  // Register the offline shell service worker ONLY in hosted mode.
  if (result.backend.mode === "hosted" && "serviceWorker" in navigator) {
    navigator.serviceWorker.register("/sw.js").catch(() => undefined);
  }
}
