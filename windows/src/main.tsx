import React from "react";
import ReactDOM from "react-dom/client";
import { App } from "./App";
import { WingmanHUD } from "./components/WingmanHUD";
import "./styles.css";

const isWingman = window.location.hash === "#wingman";

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>{isWingman ? <WingmanHUD /> : <App />}</React.StrictMode>,
);
