CREATE TABLE IF NOT EXISTS public.thread_subscriptions (
    thread_root_id BIGINT NOT NULL REFERENCES public.messages(id),
    user_id BIGINT NOT NULL REFERENCES public.users(id),
    state TEXT NOT NULL CHECK (state IN ('following', 'muted', 'default')),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (thread_root_id, user_id)
);

CREATE INDEX IF NOT EXISTS thread_subscriptions_user_state_idx
    ON public.thread_subscriptions (user_id, state);
