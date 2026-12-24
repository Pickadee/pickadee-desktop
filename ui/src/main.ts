import "./lib/savedkeys";
import "@fontsource/inter/400.css";
import "@fontsource/inter/500.css";
import "@fontsource/inter/600.css";
import "@fontsource/space-grotesk/500.css";
import "@fontsource/space-grotesk/600.css";
import "@fontsource/space-grotesk/700.css";
import "@fontsource/jetbrains-mono/400.css";
import "@fontsource/jetbrains-mono/500.css";
import "./app.css";
import "./styles/pickadee.css";
import "./styles/cull.css";
import { mount } from "svelte";
import App from "./App.svelte";
import { watchFocus } from "./lib/focusring";
import { watchPage } from "./lib/problems";

watchPage();
watchFocus();

export default mount(App, { target: document.getElementById("app")! });
