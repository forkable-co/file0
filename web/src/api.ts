//! Typed client for the file0 API (session cookie, same-origin). Small and
//! hand-written for now; a generated client (openapi-typescript off the server's
//! OpenAPI contract) can replace it when the contract is published.

export type Principal = { user_id: string; tenant_id: string };
export type Folder = { id: string; name: string; parent: string | null; created_at: string };
export type Document = { id: string; title: string; created_at: string };
export type Member = { user_id: string; email: string; display_name: string };
export type Grant = { user_id: string; relation: string };
export type Version = {
  version: number;
  byte_len: number;
  actor: string | null;
  created_at: string;
};

/** The two shareable object kinds; maps to the `/v1/documents` | `/v1/folders` path. */
export type Kind = "document" | "folder";
const base = (kind: Kind) => (kind === "document" ? "/v1/documents" : "/v1/folders");

export class ApiError extends Error {
  constructor(
    public status: number,
    message: string,
  ) {
    super(message);
  }
}

async function call<T>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(path, {
    method,
    credentials: "same-origin",
    headers: body !== undefined ? { "content-type": "application/json" } : undefined,
    body: body !== undefined ? JSON.stringify(body) : undefined,
  });
  if (!res.ok) {
    throw new ApiError(res.status, (await res.text().catch(() => "")) || res.statusText);
  }
  const text = await res.text();
  return (text ? JSON.parse(text) : undefined) as T;
}

export interface SignupReq {
  email: string;
  display_name: string;
  password: string;
  org_name: string;
}

export const api = {
  async me(): Promise<Principal | null> {
    const res = await fetch("/v1/auth/me", { credentials: "same-origin" });
    return res.ok ? ((await res.json()) as Principal) : null;
  },
  login: (email: string, password: string) =>
    call<Principal>("POST", "/v1/auth/login", { email, password }),
  signup: (req: SignupReq) => call<Principal>("POST", "/v1/auth/signup", req),
  logout: () => call<void>("POST", "/v1/auth/logout"),

  listFolders: (parent: string | null) =>
    call<Folder[]>("GET", parent ? `/v1/folders?parent=${parent}` : "/v1/folders"),
  createFolder: (name: string, parent: string | null) =>
    call<Folder>("POST", "/v1/folders", { name, parent }),
  deleteFolder: (id: string) => call<void>("DELETE", `/v1/folders/${id}`),

  listDocuments: (folder: string | null) =>
    call<Document[]>("GET", folder ? `/v1/documents?folder=${folder}` : "/v1/documents"),
  async uploadDocument(file: File, folder: string | null): Promise<Document> {
    const res = await fetch(folder ? `/v1/documents?folder=${folder}` : "/v1/documents", {
      method: "POST",
      credentials: "same-origin",
      headers: {
        "x-filename": file.name,
        "x-content-type": file.type || "application/octet-stream",
      },
      body: file,
    });
    if (!res.ok) {
      throw new ApiError(res.status, (await res.text().catch(() => "")) || res.statusText);
    }
    return (await res.json()) as Document;
  },
  deleteDocument: (id: string) => call<void>("DELETE", `/v1/documents/${id}`),
  downloadUrl: (id: string) => `/v1/documents/${id}`,

  listVersions: (id: string) => call<Version[]>("GET", `/v1/documents/${id}/versions`),
  versionDownloadUrl: (id: string, version: number) =>
    `/v1/documents/${id}/versions/${version}`,
  async uploadNewVersion(id: string, file: File): Promise<{ version: number }> {
    const res = await fetch(`/v1/documents/${id}/versions`, {
      method: "POST",
      credentials: "same-origin",
      headers: {
        "x-filename": file.name,
        "x-content-type": file.type || "application/octet-stream",
      },
      body: file,
    });
    if (!res.ok) {
      throw new ApiError(res.status, (await res.text().catch(() => "")) || res.statusText);
    }
    return (await res.json()) as { version: number };
  },
  restoreVersion: (id: string, version: number) =>
    call<{ version: number }>("POST", `/v1/documents/${id}/versions/${version}/restore`),

  listMembers: () => call<Member[]>("GET", "/v1/members"),
  listGrants: (kind: Kind, id: string) => call<Grant[]>("GET", `${base(kind)}/${id}/grants`),
  addGrant: (kind: Kind, id: string, user_id: string, relation: string) =>
    call<void>("POST", `${base(kind)}/${id}/grants`, { user_id, relation }),
  removeGrant: (kind: Kind, id: string, user_id: string, relation: string) =>
    call<void>("DELETE", `${base(kind)}/${id}/grants`, { user_id, relation }),
};
