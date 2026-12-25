// For the types of what only Vite can import, like the style sheet.
/// <reference types="vite/client" />
import { createApp } from "vue";

import App from "./App.vue";
import Download from "./screens/Download.vue";
import "./style.css";

createApp(location.pathname.startsWith("/signing/d/") ? Download : App).mount("#app");
