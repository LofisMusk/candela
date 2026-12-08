/* @refresh reload */
import { render } from "solid-js/web";
import "./styles/tokens.css";
import "./styles/global.css";
import App from "./App";
import { startSession } from "./auth/session";
import { initPwa } from "./pwa";

const root = document.getElementById("root");
if (!root) throw new Error("#root element missing from index.html");

initPwa();
startSession();
render(() => <App />, root);
