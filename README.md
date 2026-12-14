# SyncLoad

SyncLoad is a free, open-source Rust desktop app for uploading and scheduling videos across platforms.

Drop a single video onto the desktop window or choose one with the file picker. Add a title and caption, then save the draft locally. The draft stores a reference to the video file. Keep the video in its original location to use it later.

## Run from source

Install stable Rust and run this command in the project folder.

```sh
cargo run --locked
```

To test with a separate draft, set `SYNCLOAD_DATA_DIR` to an absolute directory path before starting the app.

## License

SyncLoad is available under the [MIT License](LICENSE).

## Connect a platform

Platform cards appear on the home screen and after selecting a video. Open each platform’s card to sign in and set up its own post. SyncLoad uses the browser for authorization and the system credential store for saved sign-ins. Revoking access or removing credentials may require signing in again.

### YouTube

1. Enable YouTube Data API v3 in your [Google Cloud project](https://console.cloud.google.com/apis/library/youtube.googleapis.com).
2. Set up the OAuth consent screen and create a **Desktop app** OAuth client. If your project is in testing, add your Google account as a test user. Google can expire test-user refresh tokens after seven days.
3. Download the desktop client JSON. In SyncLoad, choose **YouTube → Import Google OAuth JSON** and select it from outside your checkout. The file’s contents go into your system credential store.
4. Choose a video and open **YouTube → Post settings**. Fill in the title, choose the audience and visibility, and save.
5. In **Publish video**, choose **Upload now** or **Schedule**, then review the destinations and confirm. SyncLoad includes connected platforms with complete settings. In Schedule mode, it uploads to YouTube as private and asks YouTube to publish at the local time you entered.

### TikTok

Use **Open TikTok Studio** from the TikTok card to continue in the browser. The local TikTok settings let you save a caption, a cover timestamp note, and an intended posting time with the draft.

To enable TikTok inbox delivery during development, register a TikTok desktop app with Login Kit and obtain approved `video.upload` access. Add `user.info.basic` and register this loopback redirect URI under Desktop Login Kit settings.

    http://127.0.0.1:*/callback/

Set `TIKTOK_CLIENT_KEY` and `TIKTOK_CLIENT_SECRET` in a private terminal environment, then start the connector in that terminal.

    cargo run --locked --bin tiktok-connector

With the connector running, open **TikTok → Connect**. The connector listens only on the same computer and uses its credential store to keep TikTok tokens separate from the desktop app. Enter a TikTok caption in **Post settings** or choose **Include if the caption is empty**. **Upload now** sends the video to the inbox after you confirm. Open the inbox notification to finish the caption, cover, and publishing in TikTok. To schedule on TikTok, set the time in TikTok Studio.

[Google OAuth desktop app guide](https://developers.google.com/identity/protocols/oauth2/native-app) · [TikTok desktop Login Kit](https://developers.tiktok.com/docs/en/login-kit-desktop/) · [TikTok inbox upload](https://developers.tiktok.com/docs/en/content-posting-api-reference-upload-video)

