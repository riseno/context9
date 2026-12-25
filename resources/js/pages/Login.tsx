export default function Login() {
    return (
        <section className="flex max-w-[62ch] flex-col gap-6">
            <h1 className="font-serif text-5xl leading-tight">Log in</h1>
            <p className="text-lg text-muted">
                Reading needs no account. Log in to make an API key, or to submit or report a library.
            </p>
            <p>
                We keep your GitHub id and your login, and the date your GitHub account was made (a key needs one 30
                days old). Nothing else: no email address, no name, no avatar, no token. GitHub asks you to let context9
                read your public profile, and for no other access. You can delete your account from the account page at
                any time.
            </p>
            {/* A full page load: the route redirects to GitHub. */}
            <a
                href="/auth/github/redirect"
                className="self-start rounded-md bg-accent px-4 py-2 font-medium text-on-accent no-underline hover:bg-accent/90"
            >
                Log in with GitHub
            </a>
        </section>
    );
}
