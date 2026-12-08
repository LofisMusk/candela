import { Navigate, Route, Router } from "@solidjs/router";
import RequireAuth from "./auth/RequireAuth";
import LayoutSwitch from "./layout/LayoutSwitch";
import ForgotPassword from "./routes/ForgotPassword";
import Login from "./routes/Login";
import Register from "./routes/Register";
import ResendVerification from "./routes/ResendVerification";
import ResetPassword from "./routes/ResetPassword";
import VerifyEmail from "./routes/VerifyEmail";
import { PwaToasts } from "./pwa";

export default function App() {
  return (
    <Router
      root={(props) => (
        <>
          {props.children}
          <PwaToasts />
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
        <Route path="/" component={LayoutSwitch} />
      </Route>
      <Route path="*" component={() => <Navigate href="/" />} />
    </Router>
  );
}
