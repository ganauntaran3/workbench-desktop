import { invoke } from "@tauri-apps/api/core";

type Query = Record<string, string | number | boolean | undefined | null>;

export class ApiError extends Error {
  constructor(message: string, readonly status: number) {
    super(message);
  }
}

async function request<T>(method: string, path: string, query?: Query, body?: unknown, fallback = "Request failed."): Promise<T> {
  try {
    return await invoke<T>("workbench_request", { method, path, query: query ?? {}, body: body ?? null });
  } catch (error) {
    const failure = error as { message?: string; status?: number } | null;
    throw new ApiError(failure?.message ?? (typeof error === "string" ? error : fallback), failure?.status ?? 500);
  }
}

export const api = {
  get: <T>(path: string, query?: Query, fallback?: string) => request<T>("GET", path, query, null, fallback),
  post: <T>(path: string, fallback?: string, query?: Query) => request<T>("POST", path, query, null, fallback),
  put: <T>(path: string, body: unknown, fallback?: string) => request<T>("PUT", path, undefined, body, fallback),
};

export const messageOf = (error: unknown, fallback: string) => (error instanceof Error ? error.message : fallback);

export async function openExternal(url: string) {
  try {
    await invoke("open_external", { url });
  } catch (error) {
    console.error("Could not open link:", error);
  }
}
