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

Choose **Help** next to **Settings** to review the upload workflow. **Connect** on each platform card shows its one-time setup when needed.

Choose **Connect** on either platform card to sign in through your browser. After approval, the card shows your channel or account name with a green Connected check. The app stores the sign-in in your system credential store. Revoking access or removing credentials may require signing in again.

### YouTube

Choose a video and open **YouTube → Post settings**. Enter a title and choose the audience and visibility. Use **Publish video** to review and confirm an upload. For a schedule, SyncLoad first uploads the video as private and then asks YouTube to publish it at the selected time.

#### Build with YouTube sign-in

Enable [YouTube Data API v3](https://console.cloud.google.com/apis/library/youtube.googleapis.com) in the release's Google Cloud project and register a **Desktop app** client in [Google Auth Platform](https://console.cloud.google.com/auth/overview). For an External app in Testing, add the Google accounts that will connect as test users. Follow Google's verification process before distributing a public build that requests YouTube account access.

Set `SYNCLOAD_YOUTUBE_CLIENT_ID` in the build environment. If your Desktop app client requires a client secret for token exchange, set `SYNCLOAD_YOUTUBE_CLIENT_SECRET` there too. These are build-time values. Google treats native apps as public OAuth clients, so anything embedded in a binary can be extracted. Keep the credentials JSON and user tokens out of the repository.

```sh
cargo build --release --locked --bin syncload
```

For a local build without release configuration, choose **YouTube → Connect**, import a Desktop app OAuth JSON from outside the checkout, then choose **Continue with Google**. SyncLoad stores the imported client in the system credential store and uses it as a local override. Builds configured with a release OAuth client open Google sign-in directly.

### TikTok

For a local development build, choose **TikTok → Connect** for the connector setup instructions, then choose **Continue with TikTok** to open sign-in in your browser. Builds with a hosted connector open sign-in directly. In **TikTok → Post settings**, choose **Send to inbox** to finish the post in TikTok or **Direct Post** to publish from SyncLoad. Use **Open TikTok Studio** in TikTok's connection or post settings for manual uploads and scheduling.

#### Build with a hosted TikTok connector

Register a TikTok desktop app with Login Kit and obtain approval for `user.info.basic` and `video.upload`. Register this loopback redirect under Desktop Login Kit settings.

    http://127.0.0.1:*/callback/

Provide a secure hosted connector for the release and set `SYNCLOAD_TIKTOK_CONNECTOR_URL` to its HTTPS base URL in the build environment. The desktop app uses the connector's `GET /config`, `POST /connect`, `POST /disconnect`, and `POST /inbox` routes. The connector keeps the TikTok app secret and OAuth tokens server-side. Video files for inbox uploads pass through the connector.

The included `tiktok-connector` binary is a local development server. Run it with `TIKTOK_CLIENT_KEY` and `TIKTOK_CLIENT_SECRET` in a private terminal environment. A desktop build without a hosted connector URL uses this local connector.

```sh
cargo run --locked --bin tiktok-connector
```

#### Test TikTok Direct Post

1. In [TikTok for Developers](https://developers.tiktok.com/), open **Manage apps → SyncLoad** and switch to **Sandbox**. Add **Login Kit** and **Content Posting API**, enable **Direct Post**, and add `user.info.basic`, `video.upload`, and `video.publish`. Register the desktop redirect above, apply your changes, and add your TikTok profile under **Target users**.
2. Put `ffmpeg` and `ffprobe` on the desktop app’s PATH. SyncLoad uses them locally to check the video’s duration and create its preview for Direct Post.
3. Start the local connector with the sandbox Client Key and Client Secret in `TIKTOK_CLIENT_KEY` and `TIKTOK_CLIENT_SECRET`, then run the desktop app in a second terminal.

   ```sh
   TIKTOK_DIRECT_POST=1 cargo run --locked --bin tiktok-connector
   ```

4. Connect TikTok in SyncLoad, or choose **Manage → Reconnect** if already connected. Approve the publishing permission in the browser. Add a video, open **TikTok → Post settings**, choose **Direct Post**, then choose **Review upload**. Use a private TikTok test account and select **Only you** for the first post. SyncLoad shows the result and offers **Check TikTok status** while the post is processing.

For public direct posting, move the integration through TikTok's [app review](https://developers.tiktok.com/docs/en/app-review-guidelines) and [Content Posting API audit](https://developers.tiktok.com/application/content-posting-api). The Direct Post connector also serves `POST /direct/creator`, `POST /direct`, and `POST /direct/status`. A hosted deployment needs a connector that implements those routes and advertises Direct Post through `GET /config`.

### Instagram and Facebook Reels

Choose the platform's **Post settings** from a video draft. For a manual upload, copy the caption and open the platform or Meta Business Suite. A connected destination joins the app's upload review when you turn on **Include in SyncLoad upload review**.

To publish through the API, use a [Meta app and Facebook Login for Business](https://developers.facebook.com/documentation/instagram-platform/content-publishing) with access to your Facebook Page. Generate a **Page access token** for that Page using the [Graph API Explorer](https://developers.facebook.com/tools/explorer/) or your existing Meta integration. Paste that token and the destination ID into SyncLoad. SyncLoad stores the token in the system credential store.

- **Facebook Reels.** Enter the Facebook Page ID. The token needs `pages_show_list`, `pages_read_engagement`, and `pages_manage_posts`, and the authorizing account needs permission to create Page content. Choose **Upload now** for immediate publishing or **Schedule** to select a time more than 10 minutes and up to 29 days ahead. Facebook Page Reels are public. [Facebook Reels API](https://developers.facebook.com/documentation/video-api/guides/reels-publishing)
- **Instagram Reels.** Use a professional account linked to the Page. Enter the Instagram account ID and a Page token with `instagram_basic`, `instagram_content_publish`, and `pages_read_engagement`. Use **Upload now** for Direct Post or use Meta Business Suite to schedule. **Graph API Explorer** can show the Instagram ID in a `GET /me/accounts?fields=id,name,instagram_business_account` request made with an appropriate Facebook user token. [Instagram publishing API](https://developers.facebook.com/documentation/instagram-platform/content-publishing)

A vertical MP4 is a good starting point for either API. Instagram publication can take a few minutes to process. Meta controls account eligibility, token expiration, and App Review for apps used outside their development roles. [Graph API Explorer guide](https://developers.facebook.com/docs/graph-api/guides/explorer/)

[Google OAuth desktop app guide](https://developers.google.com/identity/protocols/oauth2/native-app) · [TikTok desktop Login Kit](https://developers.tiktok.com/docs/en/login-kit-desktop/) · [TikTok inbox upload](https://developers.tiktok.com/docs/en/content-posting-api-reference-upload-video)
