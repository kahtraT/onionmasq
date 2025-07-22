package org.torproject.onionmasq.logging;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertThrows;

import org.junit.After;
import org.junit.Before;
import org.junit.FixMethodOrder;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.junit.runners.MethodSorters;
import org.robolectric.RobolectricTestRunner;

import java.util.ArrayList;
import java.util.Iterator;
import java.util.concurrent.CountDownLatch;

@RunWith(RobolectricTestRunner.class)
@FixMethodOrder(MethodSorters.DEFAULT)
public class LogObservableTest {

    LogObservable logObservable;
    @Before
    public void setup() {
        logObservable = LogObservable.getInstance();
        logObservable.setReverseOrder(false);
        logObservable.setCapacity(1000);
        logObservable.clearLogs();
    }

    @After
    public void tearDown() {
        logObservable = null;
    }

    @Test
    public void testSetReverseOrder_existingList_reversedOrder() {
        LogObservable.getInstance().addLog("Log 1");
        LogObservable.getInstance().addLog("Log 2");
        LogObservable.getInstance().addLog("Log 3");

        assertEquals("Log 1", LogObservable.getInstance().getLiveData().getValue().get(0).content);
        LogObservable.getInstance().setReverseOrder(true);

        assertEquals("Log 3", LogObservable.getInstance().getLiveData().getValue().get(0).content);
    }


    @Test
    public void testSetReverseOrder_addToList_reversedOrder() {
        LogObservable.getInstance().setReverseOrder(true);
        LogObservable.getInstance().setCapacity(1000);

        LogObservable.getInstance().addLog("Log 1");
        LogObservable.getInstance().addLog("Log 2");
        LogObservable.getInstance().addLog("Log 3");

        assertEquals("Log 3", LogObservable.getInstance().getLiveData().getValue().get(0).content);
    }

    @Test
    public void testSetReverseOrder_multithreading_threadsafe() throws InterruptedException {
        LogObservable.getInstance().setCapacity(1000);
        CountDownLatch countDownLatch = new CountDownLatch(2);
        new Thread(() -> {
            for (int i = 0; i < 1000; i++) {
                LogObservable.getInstance().addLog("Log " + (i+1));
            }
            countDownLatch.countDown();
        }).start();

        new Thread(() -> {
            for (int i = 0; i < 1000; i++) {
                LogObservable.getInstance().setReverseOrder(i % 2 == 0);
            }
            countDownLatch.countDown();
        }).start();

       new Thread(() -> {
           // accessing the list of Logs in a different thread shouldn't cause an arrayIndex out of bounds
            for (int i = 0; i < 100; i++) {
                ArrayList<LogItem> arrayList = new ArrayList<>(LogObservable.getInstance().getLogList());
                int j = 0;
                Iterator<LogItem> iterator = arrayList.iterator();
                while (iterator.hasNext() && j < 100) {
                    String content = iterator.next().content;
                    j++;
                }
            }
        }).start();

        countDownLatch.await();
        assertEquals("Log 1", LogObservable.getInstance().getLiveData().getValue().get(0).content);
        assertEquals("Log 2", LogObservable.getInstance().getLiveData().getValue().get(1).content);
        assertEquals("Log 99", LogObservable.getInstance().getLiveData().getValue().get(98).content);
        assertEquals("Log 100", LogObservable.getInstance().getLiveData().getValue().get(99).content);
        assertEquals("Log 1", LogObservable.getInstance().getLogList().get(0).content);
        assertEquals("Log 2", LogObservable.getInstance().getLogList().get(1).content);
        assertEquals("Log 99", LogObservable.getInstance().getLogList().get(98).content);
        assertEquals("Log 100", LogObservable.getInstance().getLogList().get(99).content);
    }

    @Test
    public void testSetCapacity() {
        LogObservable.getInstance().setCapacity(100);
        LogObservable.getInstance().setReverseOrder(false);
        for (int i = 0; i < 1000; i++) {
            LogObservable.getInstance().addLog("Log " + (i+1));
        }
        assertEquals(100, LogObservable.getInstance().getLogList().size());
        assertEquals("Log 901", LogObservable.getInstance().getLogList().get(0).content);
        assertEquals("Log 1000", LogObservable.getInstance().getLogList().get(99).content);
    }

    @Test
    public void testSetCapacity_reverseOrder() {
        LogObservable.getInstance().setCapacity(100);
        LogObservable.getInstance().setReverseOrder(true);
        for (int i = 0; i < 1000; i++) {
            LogObservable.getInstance().addLog("Log " + (i+1));
        }
        assertEquals(100, LogObservable.getInstance().getLogList().size());
        assertEquals("Log 1000", LogObservable.getInstance().getLogList().get(0).content);
        assertEquals("Log 901", LogObservable.getInstance().getLogList().get(99).content);
    }

    @Test
    public void testSetCapacity_adaptListSize() {
        LogObservable.getInstance().setCapacity(1000);
        LogObservable.getInstance().setReverseOrder(false);
        for (int i = 0; i < 1000; i++) {
            LogObservable.getInstance().addLog("Log " + (i+1));
        }
        LogObservable.getInstance().setCapacity(10);
        assertEquals(10, LogObservable.getInstance().getLogList().size());
        assertEquals("Log 991", LogObservable.getInstance().getLogList().get(0).content);
        assertEquals("Log 992", LogObservable.getInstance().getLogList().get(1).content);
        assertEquals("Log 993", LogObservable.getInstance().getLogList().get(2).content);
        assertEquals("Log 994", LogObservable.getInstance().getLogList().get(3).content);
        assertEquals("Log 995", LogObservable.getInstance().getLogList().get(4).content);
        assertEquals("Log 996", LogObservable.getInstance().getLogList().get(5).content);
        assertEquals("Log 997", LogObservable.getInstance().getLogList().get(6).content);
        assertEquals("Log 998", LogObservable.getInstance().getLogList().get(7).content);
        assertEquals("Log 999", LogObservable.getInstance().getLogList().get(8).content);
        assertEquals("Log 1000", LogObservable.getInstance().getLogList().get(9).content);
    }

    @Test
    public void testSetCapacity_reverseOrder_adaptListSize() {
        LogObservable.getInstance().setCapacity(1000);
        LogObservable.getInstance().setReverseOrder(true);
        for (int i = 0; i < 1000; i++) {
            LogObservable.getInstance().addLog("Log " + (i+1));
        }
        LogObservable.getInstance().setCapacity(10);
        assertEquals(10, LogObservable.getInstance().getLogList().size());
        assertEquals("Log 1000", LogObservable.getInstance().getLogList().get(0).content);
        assertEquals("Log 999", LogObservable.getInstance().getLogList().get(1).content);
        assertEquals("Log 998", LogObservable.getInstance().getLogList().get(2).content);
        assertEquals("Log 997", LogObservable.getInstance().getLogList().get(3).content);
        assertEquals("Log 996", LogObservable.getInstance().getLogList().get(4).content);
        assertEquals("Log 995", LogObservable.getInstance().getLogList().get(5).content);
        assertEquals("Log 994", LogObservable.getInstance().getLogList().get(6).content);
        assertEquals("Log 993", LogObservable.getInstance().getLogList().get(7).content);
        assertEquals("Log 992", LogObservable.getInstance().getLogList().get(8).content);
        assertEquals("Log 991", LogObservable.getInstance().getLogList().get(9).content);
    }

    @Test
    public void testSetCapacity_throwsException() {
        assertThrows(IllegalArgumentException.class, () -> LogObservable.getInstance().setCapacity(-1));
        assertThrows(IllegalArgumentException.class, () -> LogObservable.getInstance().setCapacity(0));
        LogObservable.getInstance().setCapacity(1);
        for (int i = 0; i < 10; i++) {
            LogObservable.getInstance().addLog("Log " + (i+1));
        }
        assertEquals(1, LogObservable.getInstance().getLogList().size());
        assertEquals("Log 10", LogObservable.getInstance().getLogList().get(0).content);
    }

}
