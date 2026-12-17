import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { windowLabel } from "./lib/api";
import { Mini } from "./views/Mini";
import "./styles.css";
import "./today.css";
import "./feedback.css";

document.addEventListener(
  "pointerdown",
  () => document.documentElement.setAttribute("data-pointer", ""),
  true,
);
document.addEventListener(
  "keydown",
  () => document.documentElement.removeAttribute("data-pointer"),
  true,
);

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(<StrictMode>{windowLabel() === "mini" ? <Mini /> : <App />}</StrictMode>);
}
