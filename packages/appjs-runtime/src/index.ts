import * as nativeModule from "../../../index.js";

const native = nativeModule;

export type AppJsStyle = Record<string, unknown>;

export interface AppJsEvent {
  type: string;
  widgetId?: string;
  action?: string;
  value?: string | number | boolean;
}

const ROOT_WIDGET_ID = "__root__";
const listenersByType = new Map<string, Set<(event: AppJsEvent) => void>>();
let nativeEventListenerInstalled = false;
let runtimeExitPromise: Promise<void> | null = null;
let resolveRuntimeExit: (() => void) | null = null;

function ensureRuntimeExitPromise(): Promise<void> {
  if (runtimeExitPromise) return runtimeExitPromise;

  runtimeExitPromise = new Promise<void>((resolve) => {
    resolveRuntimeExit = resolve;
  });

  return runtimeExitPromise;
}

function notifyRuntimeExited(): void {
  if (resolveRuntimeExit) {
    resolveRuntimeExit();
  }
  resolveRuntimeExit = null;
  runtimeExitPromise = null;
}

function installNativeEventListener(): void {
  if (nativeEventListenerInstalled) return;

  native.setEventListener((...args: unknown[]) => {
    const rawEvent = typeof args[0] === "string"
      ? args[0]
      : typeof args[1] === "string"
        ? args[1]
        : null;

    const event = parseEvent(rawEvent);
    if (!event || typeof event.type !== "string") return;

    if (event.type === "runtimeExit") {
      nativeEventListenerInstalled = false;
      notifyRuntimeExited();
    }

    emitEvent(event);
  });

  nativeEventListenerInstalled = true;
}

function clearNativeEventListener(): void {
  if (!nativeEventListenerInstalled) return;
  native.clearEventListener();
  nativeEventListenerInstalled = false;
}

function ensureRuntimeStarted(): void {
  if (native.isRunning()) return;
  native.startRuntime();
  ensureRuntimeExitPromise();
}

function parseEvent(rawEvent: string | null): AppJsEvent | null {
  if (!rawEvent) return null;
  try {
    return JSON.parse(rawEvent) as AppJsEvent;
  } catch {
    return null;
  }
}

function emitEvent(event: AppJsEvent | null): void {
  if (!event || typeof event.type !== "string") return;

  const direct = listenersByType.get(event.type);
  if (direct) {
    for (const listener of direct) listener(event);
  }

  const wildcard = listenersByType.get("*");
  if (wildcard) {
    for (const listener of wildcard) listener(event);
  }
}

function styleToJson(style: AppJsStyle | null | undefined): string {
  return JSON.stringify(style ?? {});
}

function createWidget(
  id: string,
  kind: string,
  parentId: string | null = null,
  text: string | null = null,
  style: AppJsStyle | null = null,
): void {
  ensureRuntimeStarted();
  native.createWidget(id, kind, parentId ?? null, text ?? null, style ? styleToJson(style) : null);
}

function createFlexWidget(
  id: string,
  parentId: string | null,
  direction: "row" | "column",
  style: AppJsStyle | null,
): string {
  createWidget(id, "flex", parentId, null, { ...(style ?? {}), direction });
  return id;
}

function setText(id: string, text: string): void {
  ensureRuntimeStarted();
  native.setWidgetText(id, String(text));
}

function setStyle(id: string, style: AppJsStyle): void {
  ensureRuntimeStarted();
  native.setWidgetStyle(id, styleToJson(style));
}

function stop(): void {
  clearNativeEventListener();

  if (native.isRunning()) {
    native.stopRuntime();
  }

  notifyRuntimeExited();
}

function logWithLevel(level: string, message: unknown): void {
  ensureRuntimeStarted();
  native.log(level, String(message));
}

export const window = {
  create(): void {
    ensureRuntimeStarted();
    installNativeEventListener();
  },
  setTitle(title: string): void {
    ensureRuntimeStarted();
    native.setTitle(String(title));
  },
  resize(width: number, height: number): void {
    ensureRuntimeStarted();
    native.resizeWindow(Math.max(1, Math.floor(width)), Math.max(1, Math.floor(height)));
  },
  close(): void {
    ensureRuntimeStarted();
    native.closeWindow();
  },
};

export const body = {
  setStyle(style: AppJsStyle): void {
    setStyle(ROOT_WIDGET_ID, style ?? {});
  },
};

export const ui = {
  createWidget,
  removeWidget(id: string): void {
    ensureRuntimeStarted();
    native.removeWidget(id);
  },
  setText,
  setWidgetText: setText,
  setVisible(id: string, visible: boolean): void {
    ensureRuntimeStarted();
    native.setWidgetVisible(id, Boolean(visible));
  },
  setWidgetVisible(id: string, visible: boolean): void {
    ensureRuntimeStarted();
    native.setWidgetVisible(id, Boolean(visible));
  },
  setStyle,
  setWidgetStyle: setStyle,
  setStyleProperty(id: string, property: string, value: string | number | boolean): void {
    ensureRuntimeStarted();
    native.setStyleProperty(id, String(property), String(value));
  },
  setValue(id: string, value: number): void {
    ensureRuntimeStarted();
    native.setWidgetValue(id, Number(value));
  },
  setWidgetValue(id: string, value: number): void {
    ensureRuntimeStarted();
    native.setWidgetValue(id, Number(value));
  },
  setChecked(id: string, checked: boolean): void {
    ensureRuntimeStarted();
    native.setWidgetChecked(id, Boolean(checked));
  },
  setWidgetChecked(id: string, checked: boolean): void {
    ensureRuntimeStarted();
    native.setWidgetChecked(id, Boolean(checked));
  },
};

export const events = {
  on(type: string, callback: (event: AppJsEvent) => void): () => void {
    ensureRuntimeStarted();
    installNativeEventListener();

    const normalizedType = type && typeof type === "string" ? type : "*";
    const listeners = listenersByType.get(normalizedType) ?? new Set();
    listeners.add(callback);
    listenersByType.set(normalizedType, listeners);

    return () => {
      const current = listenersByType.get(normalizedType);
      if (!current) return;
      current.delete(callback);
      if (current.size === 0) listenersByType.delete(normalizedType);

      if (listenersByType.size === 0 && !native.isRunning()) {
        clearNativeEventListener();
      }
    };
  },
};

export const log = {
  debug(message: unknown): void {
    logWithLevel("debug", message);
  },
  info(message: unknown): void {
    logWithLevel("info", message);
  },
  warn(message: unknown): void {
    logWithLevel("warn", message);
  },
  error(message: unknown): void {
    logWithLevel("error", message);
  },
};

export function startRuntime(): Promise<void> {
  ensureRuntimeStarted();
  installNativeEventListener();
  return ensureRuntimeExitPromise();
}

export const start = startRuntime;

export function stopRuntime(): void {
  stop();
}

export function isRunning(): boolean {
  return native.isRunning();
}

export function label(id: string, parentId: string | null = null, text = "", style: AppJsStyle | null = null): string {
  createWidget(id, "label", parentId, text, style);
  return id;
}

export function button(id: string, parentId: string | null = null, text = "Button", style: AppJsStyle | null = null): string {
  createWidget(id, "button", parentId, text, style);
  return id;
}

export function row(id: string, parentId: string | null = null, style: AppJsStyle | null = null): string {
  return createFlexWidget(id, parentId, "row", style);
}

export function column(id: string, parentId: string | null = null, style: AppJsStyle | null = null): string {
  return createFlexWidget(id, parentId, "column", style);
}

export function box(id: string, parentId: string | null = null, style: AppJsStyle | null = null): string {
  createWidget(id, "box", parentId, null, style);
  return id;
}

export function spinner(id: string, parentId: string | null = null, style: AppJsStyle | null = null): string {
  createWidget(id, "spinner", parentId, null, style);
  return id;
}

export function progressBar(id: string, parentId: string | null = null, value = 0, style: AppJsStyle | null = null): string {
  createWidget(id, "progressBar", parentId, null, { ...(style ?? {}), progress: Number(value) });
  return id;
}

export function slider(
  id: string,
  parentId: string | null = null,
  min = 0,
  max = 1,
  value = 0,
  style: AppJsStyle | null = null,
): string {
  createWidget(id, "slider", parentId, null, {
    ...(style ?? {}),
    minValue: Number(min),
    maxValue: Number(max),
    progress: Number(value),
  });
  return id;
}

export function checkbox(
  id: string,
  parentId: string | null = null,
  checked = false,
  text = "",
  style: AppJsStyle | null = null,
): string {
  createWidget(id, "checkbox", parentId, text, { ...(style ?? {}), checked: Boolean(checked) });
  return id;
}

export function textInput(
  id: string,
  parentId: string | null = null,
  placeholder = "",
  style: AppJsStyle | null = null,
): string {
  createWidget(id, "textInput", parentId, null, { ...(style ?? {}), placeholder: String(placeholder) });
  return id;
}

export function prose(id: string, parentId: string | null = null, text = "", style: AppJsStyle | null = null): string {
  createWidget(id, "prose", parentId, text, style);
  return id;
}

const runtime = {
  window,
  body,
  ui,
  events,
  log,
  startRuntime,
  stopRuntime,
  isRunning,
  label,
  button,
  row,
  column,
  box,
  spinner,
  progressBar,
  slider,
  checkbox,
  textInput,
  prose,
};

export default runtime;
