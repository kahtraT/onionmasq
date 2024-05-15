package org.torproject.onionmasq.utils;

import androidx.annotation.WorkerThread;

import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.Future;
import java.util.concurrent.RejectedExecutionHandler;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;

public class OnionmasqThreadpoolExecutor extends ThreadPoolExecutor {
    public static final long TASK_DEBOUNCE_TIME = 500L;
    private long debounceTime = TASK_DEBOUNCE_TIME;

    public OnionmasqThreadpoolExecutor() {
        super(1,1,1000, TimeUnit.MILLISECONDS, new ArrayBlockingQueue<>(4), new ThreadPoolExecutor.DiscardOldestPolicy());
    }

    public OnionmasqThreadpoolExecutor(long debounceTime) {
        super(1,1,1000, TimeUnit.MILLISECONDS, new ArrayBlockingQueue<>(4), new ThreadPoolExecutor.DiscardOldestPolicy());
        this.debounceTime = debounceTime;
    }


    public OnionmasqThreadpoolExecutor(int corePoolSize, int maximumPoolSize, long keepAliveTime, TimeUnit unit, BlockingQueue<Runnable> workQueue, RejectedExecutionHandler handler) {
        super(corePoolSize, maximumPoolSize, keepAliveTime, unit, workQueue, handler);
    }

    @Override
    public Future<?> submit(Runnable task) {
        Future<?> future = super.submit(task);
        super.submit(this::debounce);
        return future;
    }

    /**
     * Lets the worker thread (which is part of a limited thread pool) sleep.
     * The respective executor service the worker thread belongs to filters out the oldest pending
     * task from it's execution queue. Because of this rejection strategy and the limited queue size
     * waiting on a worker thread after it did its job causes to debounce tasks that are
     * submitted repeatedly and quickly after each other.
     */
    @WorkerThread
    private void debounce() {
        try {
            Thread.sleep(this.debounceTime);
        } catch (InterruptedException e) {
            e.printStackTrace();
        }
    }
}
