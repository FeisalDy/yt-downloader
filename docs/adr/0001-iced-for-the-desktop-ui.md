# Iced for the desktop UI

The app spends nearly all its life in the tray with no window open, so low idle resource usage outweighs UI convenience. We chose Iced with its software renderer: it draws its own window without a browser engine or JavaScript, and its daemon mode keeps running with no window open. Iced describes itself as experimental, so we pin its version and upgrade deliberately; the UI is only two screens, which keeps a breaking upgrade or a later framework swap affordable.

## Considered Options

- **Electron**: most mature, but ships and runs a full browser.
- **Tauri**: smaller than Electron and more mature than Iced, but its window still runs in the system web engine.
