import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { windowLabel } from "./lib/api";
import { Mini } from "./views/Mini";
import "./styles.css";
import "./today.css";

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(<StrictMode>{windowLabel() === "mini" ? <Mini /> : <App />}</StrictMode>);
}
