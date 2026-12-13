"use strict";
// Native sign-in page (server/src/auth/native). Runs the passkey ceremonies of
// docs/api-auth.md#passkeys and, after a sign-in, follows the redirect to the
// app (`candela://auth?code=…&state=…`). The PKCE parameters were checked by
// the server when it rendered the page and are checked again on the finish.
(function () {
  var app = document.getElementById("app");
  var API = "/api/v1/auth";
  var pkce = {
    redirect_uri: app.dataset.redirectUri,
    state: app.dataset.state,
    code_challenge: app.dataset.codeChallenge,
    code_challenge_method: "S256",
  };
  var sections = ["signin", "signup", "done"];
  var message = document.getElementById("message");
  var busy = false;

  function $(id) {
    return document.getElementById(id);
  }

  function show(id) {
    sections.forEach(function (s) {
      $(s).hidden = s !== id;
    });
    say("");
  }

  function say(text, ok) {
    message.className = ok ? "ok" : "";
    message.textContent = text;
    message.hidden = !text;
  }

  function setBusy(on) {
    busy = on;
    Array.prototype.forEach.call(document.querySelectorAll("button"), function (b) {
      b.disabled = on;
    });
  }

  // ---- WebAuthn JSON (same rules as apps/web/src/auth/webauthn.ts) ----

  function toB64(buf) {
    var bytes = new Uint8Array(buf);
    var bin = "";
    for (var i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
    return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  }

  function fromB64(text) {
    var b64 = text.replace(/-/g, "+").replace(/_/g, "/").replace(/=+$/, "");
    while (b64.length % 4) b64 += "=";
    var bin = atob(b64);
    var out = new Uint8Array(bin.length);
    for (var i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out;
  }

  // WebIDL dictionaries reject `null` members; the server may send them.
  function withoutNulls(v) {
    if (Array.isArray(v)) return v.map(withoutNulls);
    if (v && typeof v === "object") {
      var o = {};
      Object.keys(v).forEach(function (k) {
        if (v[k] !== null) o[k] = withoutNulls(v[k]);
      });
      return o;
    }
    return v;
  }

  function descriptors(list) {
    return list.map(function (d) {
      var out = { type: d.type, id: fromB64(d.id) };
      if (d.transports) out.transports = d.transports;
      return out;
    });
  }

  function creationOptions(json) {
    var pk = withoutNulls(json);
    if (PublicKeyCredential.parseCreationOptionsFromJSON)
      return PublicKeyCredential.parseCreationOptionsFromJSON(pk);
    pk.challenge = fromB64(pk.challenge);
    pk.user.id = fromB64(pk.user.id);
    if (pk.excludeCredentials) pk.excludeCredentials = descriptors(pk.excludeCredentials);
    return pk;
  }

  function requestOptions(json) {
    var pk = withoutNulls(json);
    if (PublicKeyCredential.parseRequestOptionsFromJSON)
      return PublicKeyCredential.parseRequestOptionsFromJSON(pk);
    pk.challenge = fromB64(pk.challenge);
    if (pk.allowCredentials) pk.allowCredentials = descriptors(pk.allowCredentials);
    return pk;
  }

  function credentialJSON(cred) {
    if (typeof cred.toJSON === "function") return cred.toJSON();
    var r = cred.response;
    var response = { clientDataJSON: toB64(r.clientDataJSON) };
    if (r.attestationObject) {
      response.attestationObject = toB64(r.attestationObject);
      if (typeof r.getTransports === "function") response.transports = r.getTransports();
    } else {
      response.authenticatorData = toB64(r.authenticatorData);
      response.signature = toB64(r.signature);
      response.userHandle = r.userHandle ? toB64(r.userHandle) : null;
    }
    return {
      id: cred.id,
      rawId: toB64(cred.rawId),
      type: cred.type,
      authenticatorAttachment: cred.authenticatorAttachment || null,
      clientExtensionResults: cred.getClientExtensionResults
        ? cred.getClientExtensionResults()
        : {},
      response: response,
    };
  }

  // ---- API ----

  function post(path, body) {
    return fetch(API + path, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
      credentials: "omit",
      cache: "no-store",
    }).then(function (res) {
      return res
        .json()
        .catch(function () {
          return null;
        })
        .then(function (data) {
          if (res.ok) return data;
          var err = new Error((data && data.title) || "Request failed");
          err.name = "ApiError";
          err.code = (data && data.code) || "";
          err.errors = (data && data.errors) || [];
          throw err;
        });
    });
  }

  function failure(err) {
    if (!err) return "Something went wrong. Try again.";
    switch (err.name) {
      case "NotAllowedError":
      case "AbortError":
        return ""; // closed the passkey sheet or timed out
      case "InvalidStateError":
        return "This device already has a passkey for this account.";
      case "NotSupportedError":
        return "This device cannot create a passkey here.";
      case "SecurityError":
        return "Passkeys do not work on this address.";
      case "TypeError":
        return "Cannot reach the server. Check your connection and try again.";
    }
    switch (err.code) {
      case "invalid_credentials":
        return "That passkey was not accepted. Try another one.";
      case "email_not_verified":
        return "Verify your email address first: open the link we sent you, then sign in.";
      case "challenge_expired":
        return "The request expired. Try again.";
      case "rate_limited":
        return "Too many attempts. Wait a minute and try again.";
      case "passkeys_unavailable":
        return "Passkeys are not available on this server.";
      case "registration_closed":
        return "This server does not accept new accounts.";
      case "username_taken":
        return "That username is taken.";
      case "passkey_exists":
        return "This passkey is already registered.";
      case "validation_failed":
        return err.errors
          .map(function (e) {
            return e.field + ": " + e.message;
          })
          .join(". ");
    }
    return err.message || "Something went wrong. Try again.";
  }

  function run(task) {
    if (busy) return;
    setBusy(true);
    say("");
    task()
      .catch(function (err) {
        say(failure(err));
      })
      .then(function () {
        setBusy(false);
      });
  }

  function signIn() {
    var identifier = $("identifier").value.trim();
    return post("/passkeys/login/options", identifier ? { identifier: identifier } : {})
      .then(function (start) {
        return navigator.credentials
          .get({ publicKey: requestOptions(start.options.publicKey) })
          .then(function (cred) {
            var body = Object.assign(
              { challenge_id: start.challenge_id, credential: credentialJSON(cred) },
              pkce,
            );
            return post("/native/passkey/login", body);
          });
      })
      .then(function (done) {
        say("Signed in. Returning to the app…", true);
        window.location.href = done.redirect_url;
      });
  }

  function signUp() {
    var email = $("email").value.trim();
    var username = $("username").value.trim();
    if (!email || !username) return Promise.resolve(say("Enter an email address and a username."));
    return post("/passkeys/signup/options", { email: email, username: username })
      .then(function (start) {
        return navigator.credentials
          .create({ publicKey: creationOptions(start.options.publicKey) })
          .then(function (cred) {
            return post("/passkeys/signup", {
              challenge_id: start.challenge_id,
              credential: credentialJSON(cred),
            });
          });
      })
      .then(function () {
        $("done-email").textContent = email;
        show("done");
      });
  }

  var supported =
    window.isSecureContext &&
    typeof window.PublicKeyCredential === "function" &&
    navigator.credentials &&
    typeof navigator.credentials.get === "function";
  if (!supported) {
    say("This browser cannot use passkeys here. Update it or use another sign-in method.");
    setBusy(true);
    return;
  }

  $("signin-form").addEventListener("submit", function (e) {
    e.preventDefault();
    run(signIn);
  });
  $("signup-form").addEventListener("submit", function (e) {
    e.preventDefault();
    run(signUp);
  });
  $("to-signup").addEventListener("click", function () {
    show("signup");
    $("email").focus();
  });
  $("to-signin").addEventListener("click", function () {
    show("signin");
  });
  $("done-signin").addEventListener("click", function () {
    show("signin");
  });
  if (app.dataset.screen === "signup") show("signup");
})();
