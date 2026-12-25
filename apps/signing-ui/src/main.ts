// For the types of what only Vite can import, like the style sheet.
/// <reference types="vite/client" />
import { createApp } from "vue";

import App from "./App.vue";
import "./style.css";

createApp(App).mount("#app");
