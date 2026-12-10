/**
 * Script for welcome.html
 */
document.getElementById("welcomeButton").addEventListener("click", (e) => {
  // Straight to the Microsoft login; cancelling lands on the login options screen to try again.
  loginOptionsCancelEnabled(false); // False by default, be explicit.
  loginOptionsViewOnLoginSuccess = VIEWS.landing;
  loginOptionsViewOnLoginCancel = VIEWS.loginOptions;
  loginOptionMicrosoft.onclick();
});
