// Calls for /api/v1/auth (docs/api-auth.md). Token handling stays in ApiClient.
import type { ApiClient } from "./client";
import type { Accepted, User } from "./types";

const noAuth = { auth: false } as const;

export function authApi(client: ApiClient) {
  return {
    /** Signs in with email or username and adopts the returned session. */
    async login(identifier: string, password: string): Promise<User> {
      const tokens = await client.post(
        "/api/v1/auth/login",
        { identifier, password },
        noAuth,
      );
      client.setSession(tokens);
      return tokens.user;
    },

    /** Revokes the session on the server (best effort) and forgets it locally. */
    async logout(): Promise<void> {
      const refreshToken = client.refreshToken();
      client.clearSession();
      if (refreshToken === null) return;
      try {
        await client.post("/api/v1/auth/logout", { refresh_token: refreshToken }, noAuth);
      } catch {
        // Already signed out locally; the token expires on its own.
      }
    },

    register(email: string, username: string, password: string): Promise<Accepted> {
      return client.post("/api/v1/auth/register", { email, username, password }, noAuth);
    },

    verifyEmail(token: string): Promise<void> {
      return client.post("/api/v1/auth/verify-email", { token }, noAuth);
    },

    resendVerification(email: string): Promise<Accepted> {
      return client.post("/api/v1/auth/resend-verification", { email }, noAuth);
    },

    forgotPassword(email: string): Promise<Accepted> {
      return client.post("/api/v1/auth/forgot-password", { email }, noAuth);
    },

    resetPassword(token: string, password: string): Promise<void> {
      return client.post("/api/v1/auth/reset-password", { token, password }, noAuth);
    },

    me(): Promise<User> {
      return client.get("/api/v1/auth/me");
    },
  };
}

export type AuthApi = ReturnType<typeof authApi>;
