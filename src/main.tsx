import React from "react";
import ReactDOM from "react-dom/client";
import "./App.css";
import App from "./App";
import { resolveWindowChrome } from "./lib/windowChrome";

document.documentElement.dataset.windowChrome = resolveWindowChrome();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
