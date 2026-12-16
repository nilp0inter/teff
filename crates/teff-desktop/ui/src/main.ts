import "./styles.css";

import { createTauriBackend } from "./api/backend";
import { TeffApp } from "./app";

const root = document.getElementById("app");
if (root !== null) {
  new TeffApp(root, createTauriBackend());
}
