import { Route, Router } from "@solidjs/router";
import LayoutSwitch from "./layout/LayoutSwitch";
import Login from "./routes/Login";

export default function App() {
  return (
    <Router>
      <Route path="/" component={LayoutSwitch} />
      <Route path="/login" component={Login} />
    </Router>
  );
}
