import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { autoMountSupportWidget } from "@forkable-co/ui";
import App from "./App";
import { LocaleProvider } from "./i18n";
// Brand type system, bundled (self-hosted): IBM Plex Sans for UI, IBM Plex Mono
// for metadata, Archivo for the wordmark — the suite typography shared with
// word0/grid0/pdf0.
import "@fontsource/ibm-plex-sans/400.css";
import "@fontsource/ibm-plex-sans/500.css";
import "@fontsource/ibm-plex-sans/600.css";
import "@fontsource/ibm-plex-sans/700.css";
import "@fontsource/ibm-plex-mono/400.css";
import "@fontsource/ibm-plex-mono/500.css";
import "@fontsource/archivo/700.css";
import "@fontsource/archivo/800.css";
// Shared design kit (public npm): the @forkable-co/tokens CSS contract, then our
// brand.css overriding only its BRAND group, then @forkable-co/ui styles, then
// app.css last.
import "@forkable-co/tokens/tokens.css";
import "./brand.css";
import "@forkable-co/ui/ui.css";
import "./app.css";

// Suite monitor widget: no-op unless configured (window.__TYPE0_WIDGET__).
autoMountSupportWidget();

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      <LocaleProvider>
        <App />
      </LocaleProvider>
    </StrictMode>,
  );
}
