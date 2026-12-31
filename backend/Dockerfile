# Multi-stage build for Rust backend
FROM rust:1-slim-bookworm AS builder

WORKDIR /app

# Install dependencies
RUN apt-get update && apt-get install -y \
    pkg-config \
    libssl-dev \
    && rm -rf /var/lib/apt/lists/*

# Copy workspace files
COPY Cargo.toml Cargo.lock ./
COPY solvers ./solvers
COPY backend ./backend

# Build backend in release mode
WORKDIR /app/backend
RUN cargo build --release --locked

# Runtime stage
FROM debian:bookworm-slim

WORKDIR /app

# Install runtime dependencies
RUN apt-get update && apt-get install -y \
    ca-certificates \
    libssl3 \
    && rm -rf /var/lib/apt/lists/*

# Copy binary from builder
COPY --from=builder /app/target/release/mapf-server /app/mapf-server

# Copy migrations
COPY backend/migrations /app/migrations

# Copy benchmark maps, used to run leaderboard submissions
COPY maps/mapf-map /app/maps
ENV MAPS_DIR=/app/maps

# Nothing runs as root. The runner is a different user than the rest, and owns
# the directory where it listens for solvers
RUN useradd --system --uid 10001 mapf \
    && useradd --system --uid 10002 mapf-runner \
    && install -d -o mapf-runner -g mapf-runner /run/mapf-runner
USER mapf

# Expose port
EXPOSE 3000

# Run the server
CMD ["/app/mapf-server"]
