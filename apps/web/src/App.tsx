import { Navigate, Route, Router } from "@solidjs/router";
import { lazy } from "solid-js";
import RequireAuth from "./auth/RequireAuth";
import LayoutSwitch from "./layout/LayoutSwitch";
import ForgotPassword from "./routes/ForgotPassword";
import Login from "./routes/Login";
import Register from "./routes/Register";
import ResendVerification from "./routes/ResendVerification";
import ResetPassword from "./routes/ResetPassword";
import VerifyEmail from "./routes/VerifyEmail";
import PushBridge from "./notifications/PushBridge";
import { PwaToasts } from "./pwa";
import { APP_BASE, routerBase } from "./basePath";

const Settings = lazy(() => import("./settings/Settings"));

export default function App() {
  return (
    <Router
      // "" normally, "/candela" on GitHub Pages: routes and links stay "/…".
      base={routerBase(APP_BASE)}
      root={(props) => (
        <>
          {props.children}
          <PwaToasts />
          <PushBridge />
        </>
      )}
    >
      {/* Public auth screens. Emailed links point at /verify-email and /reset-password. */}
      <Route path="/login" component={Login} />
      <Route path="/register" component={Register} />
      <Route path="/verify-email" component={VerifyEmail} />
      <Route path="/resend-verification" component={ResendVerification} />
      <Route path="/forgot-password" component={ForgotPassword} />
      <Route path="/reset-password" component={ResetPassword} />
      {/* Everything else needs a session. */}
      <Route component={RequireAuth}>
        {/* Settings render over the shell, which stays mounted (chart, tabs). */}
        <Route path="/" component={LayoutSwitch}>
          <Route path="/" />
          <Route path="/settings/:section?" component={Settings} />
        </Route>
      </Route>
      <Route path="*" component={() => <Navigate href="/" />} />
    </Router>
  );
}
