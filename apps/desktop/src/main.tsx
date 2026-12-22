import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./app";
import { applyAppearance, readAppearance } from "./lib/appearance";
import "./index.css";

const root = document.getElementById("root");
if (!root) throw new Error("index.html has no #root element");

// Before the first render. Only the empty page is there earlier, for a frame or two.
applyAppearance(readAppearance());

createRoot(root).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
