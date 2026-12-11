type ConnectionHandler = { postMessage(value: null): void };

export function iosConnectionHandler(): ConnectionHandler | undefined {
  if (typeof window === 'undefined') return undefined;
  const host = window as Window & { webkit?: { messageHandlers?: { changeConnection?: ConnectionHandler } } };
  return host.webkit?.messageHandlers?.changeConnection;
}
