import java.util.*;
public class Jit {
    static int lookup(Map<Integer,Integer> map, Integer key) {
        try { return map.get(key).intValue(); }
        catch (NullPointerException e) { return 0; }
    }
    public static void main(String[] args) throws Exception {
        var m = new HashMap<Integer,Integer>();
        m.put(1, 21);
        long total = 0;
        for (int i=0; i<200000; i++) total += lookup(m,i&1);
        if (total != 2100000) throw new AssertionError(total);
        System.out.println("JIT_OK somme=" + total);
    }
}
